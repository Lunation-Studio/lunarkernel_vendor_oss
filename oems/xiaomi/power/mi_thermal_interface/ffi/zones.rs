// SPDX-License-Identifier: GPL-2.0
//! Thermal zone and cooling-device lookup and locking.

use super::*;

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
use super::generated::lunar_mihw_zone_get_by_name;

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
struct Zone(NonNull<layout::thermal_zone_device>);

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
impl Zone {
    fn get(name: &CStr) -> Result<Self> {
        let raw =
            // SAFETY: the unchanged core patch takes a device reference under thermal_list_lock;
            // name is terminated and the returned r73 layout is the one generated above.
            lunar::error::from_err_ptr(unsafe { lunar_mihw_zone_get_by_name(name.as_ptr().cast()) })?;
        Ok(Self(NonNull::new(raw.cast()).ok_or(ENODEV)?))
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
impl Drop for Zone {
    fn drop(&mut self) {
        // SAFETY: Zone owns the core accessor's device reference; all zone/cdev locks are gone.
        unsafe { bindings::put_device(ptr::addr_of_mut!((*self.0.as_ptr()).device)) };
    }
}

/// A class device created from the core-owned thermal class. Groups must be removed first.
pub(crate) struct ThermalDevice(NonNull<bindings::device>);

// SAFETY: device_unregister and reference operations can execute on any process-context task.
unsafe impl Send for ThermalDevice {}

impl ThermalDevice {
    /// Constructs the thermal device adapter.
    #[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
    pub(crate) fn new(name: &CStr) -> Result<Self> {
        let zone = Zone::get(c"cpu-0-2-0")?;
        // SAFETY: the zone reference protects class discovery; thermal class is core-owned;
        // name is a printf argument and device_create returns our unique registration reference.
        let raw = lunar::error::from_err_ptr(unsafe {
            bindings::device_create(
                (*zone.0.as_ptr()).device.class,
                ptr::null_mut(),
                72,
                ptr::null_mut(),
                c"%s".as_ptr().cast(),
                name.as_ptr(),
            )
        })?;
        Ok(Self(NonNull::new(raw).ok_or(ENODEV)?))
    }

    /// Constructs the thermal device adapter in the class of the first registered thermal zone
    /// of the device tree (HyperOS 3 form).
    #[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
    pub(crate) fn new(name: &CStr) -> Result<Self> {
        let class = Self::class().ok_or(ENODEV)?;
        // SAFETY: the thermal class is core-owned and never freed; name is a printf argument
        // and device_create returns our unique registration reference.
        let raw = lunar::error::from_err_ptr(unsafe {
            bindings::device_create(
                class,
                ptr::null_mut(),
                72,
                ptr::null_mut(),
                c"%s".as_ptr().cast(),
                name.as_ptr(),
            )
        })?;
        Ok(Self(NonNull::new(raw).ok_or(ENODEV)?))
    }

    /// Whether a registered thermal zone gives the thermal class (HyperOS 3 form); logs once
    /// while not.
    #[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
    pub(crate) fn class_ready() -> bool {
        Self::class().is_some()
    }

    /// The thermal class, from the first zone that the thermal core registered for an available
    /// child of the device-tree node thermal-zones (thermal_of registers each zone under its
    /// node name). Stock aurora reaches the private class through kernfs; a zone needs no
    /// private layout.
    #[cfg(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3)]
    fn class() -> Option<*const bindings::class> {
        static WARNED: core::sync::atomic::AtomicBool = core::sync::atomic::AtomicBool::new(false);
        let class = Node::by_name(c"thermal-zones").and_then(|zones| {
            let mut child = ptr::null_mut();
            loop {
                // SAFETY: zones holds its OF reference; the iterator puts the previous child and
                // returns the next available one with a reference, or NULL after the last.
                child = unsafe { generated::of_get_next_available_child(zones.as_ptr(), child) };
                if child.is_null() {
                    return None;
                }
                // SAFETY: the child reference keeps its name alive. The lookup compares it under
                // the thermal list lock; -ENODEV (not registered) and -EEXIST (two zones of the
                // name) are skipped.
                let zone = unsafe { generated::thermal_zone_get_zone_by_name((*child).name) };
                if let Ok(zone) = lunar::error::from_err_ptr(zone) {
                    // SAFETY: the zone was registered during the lookup above. Its class is the
                    // thermal class, allocated once by the built-in thermal core and never
                    // freed; only that pointer is read, at once. A concurrent unregister of this
                    // zone (sensor driver unbind) is the window every caller of the lookup has.
                    let class = unsafe { (*generated::thermal_zone_device(zone)).class };
                    // SAFETY: balances the iterator's reference to the current child.
                    unsafe { bindings::node_put(child) };
                    return Some(class);
                }
            }
        });
        if class.is_none() && !WARNED.swap(true, core::sync::atomic::Ordering::Relaxed) {
            pr_err!("no registered thermal zone under thermal-zones, thermal class unavailable\n");
        }
        class
    }

    /// Borrows the device backed by this retained thermal reference.
    pub(crate) fn device(&self) -> &Device {
        // SAFETY: self owns the registration reference and exposes no unregister operation.
        unsafe { Device::from_raw(self.0.as_ptr()) }
    }
}

impl Drop for ThermalDevice {
    fn drop(&mut self) {
        // SAFETY: the unique owner unregisters the exact pointer; groups have already drained.
        unsafe { bindings::device_unregister(self.0.as_ptr()) };
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
struct MutexGuard(*mut bindings::mutex);

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
impl MutexGuard {
    /// # Safety
    /// mutex is initialized and remains pinned through the returned guard; correct order held.
    unsafe fn lock(mutex: *mut bindings::mutex) -> Self {
        // SAFETY: caller retains the initialized, pinned private zone/cdev mutex.
        unsafe { bindings::mutex_lock(mutex) };
        Self(mutex)
    }
}

#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
impl Drop for MutexGuard {
    fn drop(&mut self) {
        // SAFETY: this same-task guard owns exactly this private mutex acquisition.
        unsafe { bindings::mutex_unlock(self.0) };
    }
}

/// Walks private thermal trip instances under the core's zone -> cdev lock ordering.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
pub(crate) fn xpu_limit(zone: &CStr, name: &CStr, level: c_ulong) -> Result {
    let zone = Zone::get(zone)?;
    let tz = zone.0.as_ptr();
    // SAFETY: the accessor pins tz. Its mutex excludes trip/instance unbind; each cdev lock
    // excludes provider removal/ops changes while its instance remains linked. Raw field access
    // avoids creating Rust references to concurrently owned kernel objects.
    unsafe {
        let _zone_lock = MutexGuard::lock(ptr::addr_of_mut!((*tz).lock));
        let mut max = 0;
        for n in 0..(*tz).num_trips {
            let trip = ptr::addr_of_mut!((*tz).trips)
                .cast::<layout::thermal_trip_desc>()
                .add(n as usize);
            let head = ptr::addr_of_mut!((*trip).thermal_instances);
            let mut node = (*head).next;
            while node != head {
                let instance = node
                    .cast::<u8>()
                    .sub(core::mem::offset_of!(layout::thermal_instance, trip_node))
                    .cast::<layout::thermal_instance>();
                let cdev = (*instance).cdev;
                let _cdev_lock = MutexGuard::lock(ptr::addr_of_mut!((*cdev).lock));
                if bindings::strcmp((*cdev).type_, name.as_ptr().cast()) == 0 {
                    // Preserve reuse of max after get_max_state errors and upper below lower.
                    thermal_max(cdev, &mut max);
                    (*instance).upper = max.min(level);
                }
                node = (*node).next;
            }
        }
    }
    Ok(())
}

/// # Safety
/// cdev and its registered ops are live under cdev->lock; max is one initialized ulong slot.
#[cfg(not(CONFIG_LUNAR_XIAOMI_POWER_MI_THERMAL_INTERFACE_STOCK_OS3))]
#[export_name = "ti_thermal_max"]
#[inline(never)]
/// Invokes the cooling-device maximum-state query.
pub(super) unsafe extern "C" fn thermal_max(
    cdev: *mut layout::thermal_cooling_device,
    max: *mut c_ulong,
) -> i32 {
    // SAFETY: registered cooling devices have get_max_state; the outer locked walk retains ops.
    let callback = unsafe { (*(*cdev).ops).get_max_state }.expect("registered get_max_state");
    // SAFETY: exact C function type and retained lock; max is exclusive initialized storage.
    unsafe { callback(cdev, max) }
}
