# Lunar QEMU section. Compare the cached cpuset name answers with the locked copy
# for the reading task, across nesting, truncation, renames and sibling changes.
# Needs lunar_shim loaded; compatible with BusyBox sh.
B=/bin/busybox
cpuset_root=/dev/cpuset
cpuset_file=/proc/lunar_shim/cpuset
cpuset_checks=0
cpuset_failures=0
# From 6.15 kernfs names are RCU-protected and the cache is not built.
case $($B uname -r) in
    6.1[5-9]*|6.[2-9][0-9]*|[7-9].*) cpuset_cached=false;;
    *) cpuset_cached=true;;
esac
cpuset_check() {
    cpuset_label=$1; shift
    cpuset_checks=$((cpuset_checks + 1))
    if "$@"; then echo "CPUSET test $cpuset_label PASS"; else
        echo "CPUSET test $cpuset_label FAIL $cpuset_seen"
        cpuset_failures=$((cpuset_failures + 1))
    fi
}
cpuset_expect_line() {
    cpuset_seen=$(cat "$cpuset_file") || return 1
    test "$cpuset_seen" = "$1"
}
# cpuset_expect LABEL EQ EXACT PREFIX: EXACT and PREFIX are the cache answers
# (Some(true), Some(false) or None); without the cache both are None. Read twice
# so that the second read is answered from the slot the first one filled.
cpuset_expect() {
    if [ "$cpuset_cached" = true ]; then
        cpuset_line="eq=$2 exact=$3 prefix=$4"
    else
        cpuset_line="eq=$2 exact=None prefix=None"
    fi
    cpuset_check "$1.miss" cpuset_expect_line "$cpuset_line"
    cpuset_check "$1.hit" cpuset_expect_line "$cpuset_line"
}
cpuset_enter() {
    echo $$ > "$cpuset_root/$1/tasks"
}
cpuset_mkdir() {
    $B mkdir "$cpuset_root/$1" || return 1
    cat "$cpuset_root/cpuset.cpus" > "$cpuset_root/$1/cpuset.cpus" || return 1
    cat "$cpuset_root/cpuset.mems" > "$cpuset_root/$1/cpuset.mems"
}
cpuset_seen=
$B rmmod lunar_shim_user 2>/dev/null
$B rmmod lunar_shim 2>/dev/null
$B mkdir -p "$cpuset_root"
cpuset_check mount $B mount -t cgroup -o cpuset none "$cpuset_root"
cpuset_check load $B insmod /lib/modules/lunar_shim.ko
cpuset_long=background_name_longer_than_the_cache
for cpuset_group in background backgroundX "$cpuset_long" fg fg/background bgtmp; do
    cpuset_check "mkdir.$cpuset_group" cpuset_mkdir "$cpuset_group"
done
cpuset_enter .
cpuset_expect root false 'Some(false)' 'Some(false)'
cpuset_enter background
cpuset_expect background true 'Some(true)' 'Some(true)'
cpuset_enter backgroundX
cpuset_expect backgroundX false 'Some(false)' 'Some(true)'
cpuset_enter "$cpuset_long"
cpuset_expect truncated false 'Some(false)' 'Some(true)'
# Nested groups are answered by the locked copy only.
cpuset_enter fg/background
cpuset_expect nested true None None
cpuset_enter fg
cpuset_expect fg false 'Some(false)' 'Some(false)'
# Rename the group the shell is in, to and from the matching name.
cpuset_enter .
cpuset_check rmdir.background $B rmdir "$cpuset_root/background"
cpuset_enter bgtmp
cpuset_expect rename.before false 'Some(false)' 'Some(false)'
cpuset_check rename.to $B mv "$cpuset_root/bgtmp" "$cpuset_root/background"
cpuset_expect rename.to true 'Some(true)' 'Some(true)'
cpuset_check rename.back $B mv "$cpuset_root/background" "$cpuset_root/bgtmp"
cpuset_expect rename.back false 'Some(false)' 'Some(false)'
cpuset_check rename.again $B mv "$cpuset_root/bgtmp" "$cpuset_root/background"
cpuset_expect rename.again true 'Some(true)' 'Some(true)'
# A new or removed sibling changes the parent's revision but not the answer.
cpuset_check sibling.mkdir cpuset_mkdir sibling
cpuset_expect sibling.added true 'Some(true)' 'Some(true)'
cpuset_check sibling.rmdir $B rmdir "$cpuset_root/sibling"
cpuset_expect sibling.removed true 'Some(true)' 'Some(true)'
cpuset_enter .
cpuset_expect root.again false 'Some(false)' 'Some(false)'
for cpuset_group in background backgroundX "$cpuset_long" fg/background fg; do
    cpuset_check "rmdir.$cpuset_group" $B rmdir "$cpuset_root/$cpuset_group"
done
# A remounted hierarchy numbers its nodes and the root's revision from the
# start again, so the first group of each new hierarchy repeats the same key.
cpuset_hierarchy() {
    $B awk '$1 == "cpuset" { print $2 }' /proc/cgroups
}
# Removed groups stay linked until their last reference drops, and an unmounted
# hierarchy with children is kept for the next mount, so remount until the
# hierarchy is new.
cpuset_new_hierarchy() {
    cpuset_tries=0
    while [ "$cpuset_tries" -lt 30 ]; do
        $B umount "$cpuset_root" || return 1
        $B mount -t cgroup -o cpuset none "$cpuset_root" || return 1
        test "$(cpuset_hierarchy)" != "$cpuset_old_hierarchy" && return 0
        cpuset_tries=$((cpuset_tries + 1))
        $B sleep 1
    done
    return 1
}
cpuset_remount() {
    cpuset_old_hierarchy=$(cpuset_hierarchy)
    cpuset_check "$1.hierarchy" cpuset_new_hierarchy
    cpuset_check "$1.mkdir" cpuset_mkdir "$2"
    cpuset_enter "$2"
}
cpuset_remount remount.first background
cpuset_expect remount.first true 'Some(true)' 'Some(true)'
cpuset_enter .
cpuset_check remount.first.rmdir $B rmdir "$cpuset_root/background"
cpuset_remount remount.second fg
cpuset_expect remount.second false 'Some(false)' 'Some(false)'
cpuset_enter .
cpuset_check remount.second.rmdir $B rmdir "$cpuset_root/fg"
cpuset_check unload $B rmmod lunar_shim
cpuset_check umount $B umount "$cpuset_root"
echo "CPUSET test total=$cpuset_checks failures=$cpuset_failures"
