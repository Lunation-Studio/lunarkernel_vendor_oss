# Lunar QEMU section. Drive lunar_memcg: memcg v1 files (values, errors, flags,
# cfg), cpu controller v1 files (the css a handler gets), the reclaim hooks of the zram OEM layer, the eventfd error path and the
# file LRU walk. Compatible with BusyBox sh. Signalling a real eventfd needs a
# program that creates one; BusyBox has none, so only the refusal of a
# descriptor that is not an eventfd runs here. File pages need a block file
# system (tmpfs pages sit on the anon LRU): a vfat or ext2 image on loop0, and
# swap on loop1.
B=/bin/busybox
memcg_root=/dev/memcg
memcg_cpu=/dev/lunar_cpuctl
memcg_dir=$memcg_root/lunar_memcg_child
memcg_fs=/tmp/lunar_memcg_fs
memcg_img=/tmp/lunar_memcg.img
memcg_swap=/tmp/lunar_memcg.swap
memcg_gen=/sys/kernel/mm/lru_gen/enabled
case "$($B uname -r)" in 6.12*) memcg_moves=1;; *) memcg_moves=0;; esac
memcg_checks=0
memcg_failures=0
memcg_check() {
    memcg_label=$1; shift
    memcg_checks=$((memcg_checks + 1))
    if "$@"; then echo "MEMCG test $memcg_label PASS"; else
        echo "MEMCG test $memcg_label FAIL $memcg_seen"
        memcg_failures=$((memcg_failures + 1))
    fi
}
memcg_seen=
# memcg_read FILE EXPECTED: the file reads exactly EXPECTED.
memcg_read() {
    memcg_seen=$(cat "$1" 2>&1) || return 1
    test "$memcg_seen" = "$2"
}
# memcg_write_fails FILE VALUE ERROR: the write fails and the shell reports ERROR.
memcg_write_fails() {
    memcg_seen=$( (echo "$2" > "$1") 2>&1) && return 1
    case "$memcg_seen" in *"$3"*) return 0;; esac
    return 1
}
memcg_field() {
    $B sed -n "s/.* $1=\([0-9]*\).*/\1/p" "$memcg_root/memory.lunar_memcg.hooks"
}
$B rmmod lunar_memcg 2>/dev/null
$B mkdir -p "$memcg_root" /tmp
# No tune_swappiness call may fall between the attachments of its two probes:
# reclaim makes none while there is no swap.
memcg_seen=$($B sed 1d /proc/swaps)
memcg_check swap.off test -z "$memcg_seen"
memcg_check mount $B mount -t cgroup -o memory none "$memcg_root"
memcg_check load $B insmod /lib/modules/lunar_memcg.ko
f=$memcg_root/memory.lunar_memcg
memcg_check value.initial memcg_read "$f.value" 0
memcg_check value.write sh -c "echo 42 > $f.value"
memcg_check value.read memcg_read "$f.value" 42
memcg_check signed.write sh -c "echo -7 > $f.signed"
memcg_check signed.read memcg_read "$f.signed" -7
memcg_check note.write sh -c "echo '  9  ' > $f.note"
memcg_check note.read memcg_read "$f.note" "note 9"
memcg_check note.invalid memcg_write_fails "$f.note" abc "Invalid argument"
# A read handler's error reads as C's -errno: -EPERM in u64 and s64 files.
memcg_check denied.u64 memcg_read "$f.denied" 18446744073709551615
memcg_check denied.s64 memcg_read "$f.denied_signed" -1
memcg_check mode.rw test "$($B stat -c %a "$f.value")" = 644
memcg_check mode.ro test "$($B stat -c %a "$f.denied")" = 444
memcg_check mode.wo test "$($B stat -c %a "$f.event")" = 200
memcg_check cfg.absent test ! -e "$f.absent"
memcg_check root.only test -e "$f.root"
memcg_check root.not test ! -e "$f.child"
memcg_check mkdir $B mkdir "$memcg_dir"
c=$memcg_dir/memory.lunar_memcg
memcg_check child.has test -e "$c.child"
memcg_check child.not test ! -e "$c.root"
memcg_check child.value memcg_read "$c.value" 42
memcg_check child.hooks test ! -e "$c.hooks"
# The root memcg has id 1 and is never dying; a child gets another id.
memcg_seen=$(cat "$f.state")
memcg_check state.root $B sh -c "echo '$memcg_seen' | $B grep -q '^state id=1 dying=0 anon=[0-9]* file=[0-9]* refault=[0-9]* raw=1$'"
memcg_seen=$(cat "$c.state")
memcg_check state.child $B sh -c "echo '$memcg_seen' | $B grep -q '^state id=[0-9]* dying=0 .* raw=1$'"
memcg_check state.child_id test "${memcg_seen#state id=1 }" = "$memcg_seen"
# A descriptor that is not an eventfd: EINVAL; one that is not open: EBADF.
memcg_check event.not memcg_write_fails "$f.event" 0 "Invalid argument"
memcg_check event.closed memcg_write_fails "$f.event" 1000 "Bad file descriptor"
# memcg_walk_field NAME: a number of the last walk.
memcg_walk_field() {
    echo "$memcg_walk" | $B sed -n "s/.* $1=\([0-9]*\).*/\1/p"
}
memcg_usage() {
    cat "$memcg_dir/memory.usage_in_bytes"
}
memcg_page=$($B sed -n 's/^KernelPageSize: *\([0-9]*\) kB/\1/p' /proc/self/smaps | $B head -n 1)
memcg_page=$((${memcg_page:-4} * 1024))
# memcg_walk_case LABEL FILE: write FILE from the child, walk the child's file
# LRU, and check that the walk took pages off it (and, on 6.12, moved them to
# the root, so the child's usage drops).
memcg_walk_case() {
    echo $$ > "$memcg_dir/tasks"
    $B dd if=/dev/zero of="$memcg_fs/$2" bs=4096 count=256 2>/dev/null
    $B sync
    echo $$ > "$memcg_root/tasks"
    memcg_before=$(memcg_usage)
    memcg_check "$1.write" sh -c "echo 4096 > $c.walk"
    memcg_walk=$(cat "$c.walk")
    memcg_after=$(memcg_usage)
    echo "MEMCG $1 $memcg_walk usage=$memcg_before->$memcg_after"
    memcg_seen="$memcg_walk"
    memcg_check "$1.scanned" test "$(memcg_walk_field scanned)" -gt 0
    memcg_check "$1.isolated" test "$(memcg_walk_field isolated)" -gt 0
    if [ "$memcg_moves" = 1 ]; then
        memcg_moved=$(memcg_walk_field moved)
        memcg_check "$1.moved" test "${memcg_moved:-0}" -gt 0
        # Every moved page leaves the child's page counter (more may go back
        # from the per-CPU charge stock); a double uncharge shows up as a
        # page counter underflow once the child empties.
        memcg_seen="usage $memcg_before -> $memcg_after, page $memcg_page"
        memcg_check "$1.uncharged" test $((memcg_before - memcg_after)) -ge $((${memcg_moved:-0} * memcg_page))
    fi
}
# memcg_node NAME: make the block node /dev/NAME from sysfs (the initramfs
# has only console, null and the serial port).
memcg_node() {
    test -b "/dev/$1" && return 0
    memcg_dev=$(cat "/sys/block/$1/dev") || return 1
    $B mknod "/dev/$1" b "${memcg_dev%%:*}" "${memcg_dev##*:}"
}
memcg_applet() {
    $B --list | $B grep -qx "$1"
}
# memcg_fs_up: a file system on loop0, mounted on $memcg_fs.
memcg_fs_up() {
    memcg_seen="no mkfs applet"
    memcg_loop0=0
    for memcg_tool in mkfs.vfat mkdosfs mkfs.ext2 mke2fs ""; do
        test -z "$memcg_tool" && return 1
        memcg_applet "$memcg_tool" && break
    done
    memcg_seen=$(memcg_node loop0 2>&1) || return 1
    memcg_seen=$($B dd if=/dev/zero of="$memcg_img" bs=1M count=16 2>&1) || return 1
    memcg_seen=$($B losetup /dev/loop0 "$memcg_img" 2>&1) || return 1
    memcg_loop0=1
    case "$memcg_tool" in
        mkfs.vfat|mkdosfs) memcg_type=vfat; memcg_seen=$($B "$memcg_tool" /dev/loop0 2>&1);;
        *) memcg_type=ext2; memcg_seen=$($B "$memcg_tool" -q /dev/loop0 2>&1);;
    esac || return 1
    $B mkdir -p "$memcg_fs"
    memcg_seen=$($B mount -t "$memcg_type" /dev/loop0 "$memcg_fs" 2>&1) || return 1
    memcg_mounted=1
}
# memcg_swap_up: swap on loop1. Reclaim calls tune_swappiness only when anon
# pages could go to swap.
memcg_swap_up() {
    memcg_loop1=0
    for memcg_tool in mkswap swapon swapoff; do
        memcg_seen="no $memcg_tool applet"
        memcg_applet "$memcg_tool" || return 1
    done
    memcg_seen=$(memcg_node loop1 2>&1) || return 1
    memcg_seen=$($B dd if=/dev/zero of="$memcg_swap" bs=1M count=8 2>&1) || return 1
    memcg_seen=$($B losetup /dev/loop1 "$memcg_swap" 2>&1) || return 1
    memcg_loop1=1
    memcg_seen=$($B mkswap /dev/loop1 2>&1) || return 1
    memcg_seen=$($B swapon /dev/loop1 2>&1) || return 1
    memcg_swapped=1
}
test -c /dev/zero || $B mknod /dev/zero c 1 5
memcg_loop0=0
memcg_loop1=0
memcg_mounted=0
memcg_swapped=0
memcg_gen_was=
if [ -e "$memcg_gen" ]; then
    memcg_gen_was=$(cat "$memcg_gen")
fi
memcg_check fs.up memcg_fs_up
memcg_check swap.up memcg_swap_up
# The walk over the LRU the kernel booted with (the multi-gen LRU when it is on),
# then over the classic LRU.
if [ -n "$memcg_gen_was" ] && [ "$memcg_gen_was" != 0x0000 ]; then
    memcg_walk_case walk.gen data1
    echo 0 > "$memcg_gen"
fi
memcg_walk_case walk.classic data2
# Reclaim from the child on the classic LRU: shrink_node, shrink_node_memcgs,
# tune_scan_type and both tune_swappiness probes run.
echo $$ > "$memcg_dir/tasks"
$B dd if=/dev/zero of="$memcg_fs/data3" bs=4096 count=256 2>/dev/null
$B sync
echo $$ > "$memcg_root/tasks"
echo 1 > "$memcg_dir/memory.force_empty" 2>/dev/null
if [ -n "$memcg_gen_was" ]; then
    echo "$memcg_gen_was" > "$memcg_gen"
fi
# Release only what this section set up.
if [ "$memcg_swapped" = 1 ]; then $B swapoff /dev/loop1; fi
if [ "$memcg_loop1" = 1 ]; then $B losetup -d /dev/loop1; fi
if [ "$memcg_mounted" = 1 ]; then $B umount "$memcg_fs"; fi
if [ "$memcg_loop0" = 1 ]; then $B losetup -d /dev/loop0; fi
$B rm -f "$memcg_img" "$memcg_swap"
memcg_check rmdir $B rmdir "$memcg_dir"
memcg_seen=$($B dmesg | $B grep "page_counter underflow")
memcg_check uncharge.once test -z "$memcg_seen"
memcg_seen=$(cat "$memcg_root/memory.lunar_memcg.hooks")
echo "MEMCG $memcg_seen"
# should_memcg_bypass runs only in global multi-gen LRU reclaim, and the free
# hook from a work item after the rmdir, so neither is counted here.
for memcg_hook in alloc online charge add_folio shrink_node shrink_memcgs scan_type swappiness first; do
    memcg_check "hook.$memcg_hook" test "$(memcg_field "$memcg_hook")" -gt 0
done
# The late probe was attached first, so only its priority puts it second.
memcg_check hook.late test "$(memcg_field misordered)" -eq 0
# The cpu controller's files: each handler gets the css of the directory it
# was called in (its id and name), on a v1 hierarchy of the cpu controller.
$B mkdir -p "$memcg_cpu"
memcg_check cpu.mount $B mount -t cgroup -o cpu none "$memcg_cpu"
g=$memcg_cpu/cpu.lunar_memcg
memcg_check cpu.root.id memcg_read "$g.id" 1
memcg_check cpu.root.name test ! -e "$g.name"
memcg_check cpu.mkdir $B mkdir "$memcg_cpu/lunar_cpu_child"
h=$memcg_cpu/lunar_cpu_child/cpu.lunar_memcg
memcg_cpu_id=$(cat "$h.id")
memcg_seen="id $memcg_cpu_id"
memcg_check cpu.child.id test "${memcg_cpu_id:-0}" -gt 1
memcg_check cpu.child.id_write sh -c "echo $memcg_cpu_id > $h.id"
memcg_check cpu.child.id_wrong memcg_write_fails "$h.id" 1 "Invalid argument"
memcg_check cpu.child.name memcg_read "$h.name" "lunar_cpu_child $memcg_cpu_id"
memcg_check cpu.child.name_write sh -c "echo lunar_cpu_child > $h.name"
memcg_check cpu.child.name_wrong memcg_write_fails "$h.name" other "Invalid argument"
memcg_check cpu.mode.rw test "$($B stat -c %a "$h.id")" = 644
memcg_check cpu.rmdir $B rmdir "$memcg_cpu/lunar_cpu_child"
memcg_check unload $B rmmod lunar_memcg
memcg_check gone test ! -e "$f.value"
memcg_check cpu.gone test ! -e "$g.id"
memcg_check umount $B umount "$memcg_root"
memcg_check cpu.umount $B umount "$memcg_cpu"
echo "MEMCG test total=$memcg_checks failures=$memcg_failures"
test "$memcg_failures" -eq 0
