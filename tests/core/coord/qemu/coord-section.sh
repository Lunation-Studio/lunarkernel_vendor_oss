# SPDX-License-Identifier: GPL-2.0-only
# QEMU section of the coord client (see ../README.md): every section of the
# client, the module section with the deferred or already loaded
# lunar_coord_mod.ko, then the stats, the providers of each item and the
# lunar lines and warnings of the kernel log.
echo "COORD-RUN begin"
/plugin/coord_client module=/lib/modules/lunar_coord_mod.ko
echo "COORD-RUN rc=$?"
echo "COORD-RUN state-stats"
cat /sys/kernel/lunar/core/state/stats
echo "COORD-RUN ctx-stats"
cat /sys/kernel/lunar/core/ctx/stats
echo "COORD-RUN boost-stats"
cat /sys/kernel/lunar/core/boost/stats
echo "COORD-RUN providers"
for i in display charging thermal top_app category power_mode; do echo "$i: $(cat /sys/kernel/lunar/core/state/$i/providers | tr '\n' ';')"; done
echo "COORD-RUN dmesg"
dmesg | grep -i -E "warn|bug:|oops|call trace|lunar|coord" | grep -v "LUNAR-" | tail -60
echo "COORD-RUN end"
