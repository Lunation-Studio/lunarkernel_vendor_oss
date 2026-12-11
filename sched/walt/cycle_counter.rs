// SPDX-License-Identifier: GPL-2.0-only

//! The hardware cycle counters: the per-CPU counters of the cpufreq hardware and the per-cluster
//! gclk counters, each probed by a platform driver and published as WALT's cycle counter.
#![deny(unsafe_code)]

use lunar::cpu::PossibleCpu;

use crate::ffi::cycle_counter::{
    self as hw,
    CpufreqPublished,
    Device,
    GclkPublished,
    Mapping,
    SocData,
    EBUSY,
    EINVAL,
    ENODEV,
    ENOMEM,
    MAX_CLUSTERS, //
};

/// The offset of a core's counter in an accumulative block (C `CYCLE_CNTR_OFFSET()`), truncated
/// to the C `u16`.
fn offset(core_id: i32, accumulative: bool) -> u16 {
    if accumulative {
        core_id.wrapping_add(1).wrapping_mul(4) as u16
    } else {
        0
    }
}

/// The cycles of `cpu` from its domain's cpufreq hardware.
pub(crate) fn cpufreq_read(published: &CpufreqPublished, cpu: PossibleCpu) -> u64 {
    let Some(domain) = hw::domain(hw::cpu_cluster(cpu)) else {
        return 0;
    };
    let Some(counter) = published.counter(cpu) else {
        return 0;
    };
    let counter = counter.lock();
    let offset = offset(hw::core_id(cpu), domain.soc().accumulative_counter);
    let value = domain.read_cycles(offset);
    let prev = counter.prev();
    let delta = if value < prev {
        // Counter overflow, one short of a true wrap as in the C.
        u32::MAX.wrapping_sub(prev).wrapping_add(value)
    } else {
        value.wrapping_sub(prev)
    };
    counter.advance(u64::from(delta), value)
}

/// The cycles of `cpu`'s cluster from its gclk counter.
pub(crate) fn gclk_read(published: &GclkPublished, cpu: PossibleCpu) -> u64 {
    let index = hw::cluster_id(cpu);
    let Some(base) = hw::cluster_base(index) else {
        return 0;
    };
    let Some(counter) = published.counter(index) else {
        return 0;
    };
    let counter = counter.lock();
    let value = base.read();
    let prev = counter.prev();
    let delta = if value < prev {
        // Counter overflow, one short of a true wrap as in the C.
        u64::MAX.wrapping_sub(prev).wrapping_add(value)
    } else {
        value.wrapping_sub(prev)
    };
    counter.advance(delta, value)
}

pub(crate) fn cpufreq_probe(device: &Device<'_>) -> i32 {
    let mut ret = -ENODEV;
    for cluster in hw::clusters() {
        let (node, index) = match hw::freq_domain(cluster.first_cpu()) {
            Ok(domain) => domain,
            Err(err) => return err,
        };
        ret = 0;
        // As in the C, the probe keeps the reference to the cpufreq hardware node.
        let _ = node;
        let index = index as i32;

        let Some(res) = device.mem(index as u32) else {
            device.mem_error(index);
            return -ENODEV;
        };

        let Some(base) = device.ioremap(&res) else {
            device.map_error(&res);
            return -ENOMEM;
        };

        // WALT BUG()s on more than MAX_CLUSTERS clusters, so this does not fail.
        let Some(id) = hw::cluster_index(cluster.id()) else {
            return -EINVAL;
        };
        let soc = device.match_data();
        hw::set_domain(id, soc, Some(&base));

        // The C dereferences the missing match data of a device bound by driver_override.
        let Some(soc) = soc else {
            return -ENODEV;
        };
        // HW should be in enabled state to proceed.
        if !base.enabled(soc) {
            device.domain_error(index);
            return -ENODEV;
        }
    }

    if let Some(claim) = hw::claim() {
        hw::publish_cpufreq(claim);
        return 0;
    }

    ret
}

pub(crate) fn gclk_probe(device: &Device<'_>) -> i32 {
    for cluster in hw::clusters() {
        // WALT builds clusters from possible CPUs; C indexes the topology without a check.
        let Some(cpu) = cluster.first_possible() else {
            return -ENODEV;
        };
        let index = hw::cluster_id(cpu);
        let Some(res) = device.mem(index as u32) else {
            device.mem_error(index);
            return -ENODEV;
        };

        if !device.request(&res) {
            device.request_error(&res);
            return -EBUSY;
        }

        let Some(base) = device.ioremap(&res) else {
            device.map_error(&res);
            return -ENOMEM;
        };

        // The C writes past ncc_data for a topology cluster ID from MAX_CLUSTERS on.
        let Some(index) = hw::cluster_index(index) else {
            return -EINVAL;
        };
        hw::set_cluster_base(index, base);
    }

    if let Some(claim) = hw::claim() {
        hw::publish_gclk(claim);
        return 0;
    }

    -ENODEV
}

/// Maps each cluster's cpufreq hardware from its CPU's `qcom,freq-domain` node and checks it.
fn map_domains(
    mapped: &mut [Option<Mapping>; MAX_CLUSTERS],
    socs: &mut [Option<&'static SocData>; MAX_CLUSTERS],
) -> Result<(), i32> {
    for cluster in hw::clusters() {
        // WALT BUG()s on more than MAX_CLUSTERS clusters, so this does not fail.
        let id = hw::cluster_index(cluster.id()).ok_or(-EINVAL)?;
        let cpu = cluster.first_cpu();
        let (node, index) = hw::freq_domain(cpu)?;

        if node.compatible(c"qcom,cpufreq-epss") {
            socs[id] = Some(hw::EPSS);
        } else if node.compatible(c"qcom,cpufreq-hw") {
            socs[id] = Some(hw::HW);
        }
        if socs[id].is_some() {
            mapped[id] = node.iomap(index);
        }
        node.put();
        let (Some(soc), Some(mapping)) = (socs[id], mapped[id].as_ref()) else {
            return Err(-ENODEV);
        };

        // HW should be in enabled state to proceed.
        if !mapping.enabled(soc) {
            hw::cpu_error(cpu);
            return Err(-ENODEV);
        }
    }
    Ok(())
}

/// Reads the counters through the cpufreq hardware node that each CPU's `qcom,freq-domain`
/// points to, for device trees without a `/soc/walt` node.
///
/// The counters are only read, and `of_iomap()` does not claim the regions that
/// qcom-cpufreq-hw already owns.
pub(crate) fn from_cpufreq_node() -> i32 {
    let mut mapped = [const { None }; MAX_CLUSTERS];
    let mut socs = [None; MAX_CLUSTERS];
    // As in C, a published counter is checked after the mapping and before the domain slots
    // change.
    let claim = match map_domains(&mut mapped, &mut socs).and_then(|()| hw::claim().ok_or(-EBUSY)) {
        Ok(claim) => claim,
        Err(ret) => {
            for mapping in mapped.into_iter().flatten() {
                mapping.unmap();
            }
            return ret;
        }
    };

    for cluster in hw::clusters() {
        let Some(id) = hw::cluster_index(cluster.id()) else {
            continue;
        };
        let base = mapped[id].take().map(Mapping::keep);
        hw::set_domain(id, socs[id], base.as_ref());
    }
    hw::publish_cpufreq(claim);
    0
}
