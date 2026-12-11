# Lunar QEMU section. Compare native and legacy parameters in one kernel.
B=/bin/busybox
mkdir -p /tmp
param_checks=0
param_failures=0
param_check() {
    param_label=$1; shift
    param_checks=$((param_checks + 1))
    if "$@"; then echo "PARAM test $param_label PASS"; else
        echo "PARAM test $param_label FAIL"
        param_failures=$((param_failures + 1))
    fi
}
param_same() {
    param_check "$1" test "$2" = "$3"
}
param_read_same() {
    param_new_value=$(cat "$param_new/$1") || return 1
    param_old_value=$(cat "$param_old/$1") || return 1
    test "$param_new_value" = "$param_old_value"
}
param_mode_same() {
    param_new_mode=$($B stat -c %a "$param_new/$1") || return 1
    param_old_mode=$($B stat -c %a "$param_old/$1") || return 1
    test "$param_new_mode" = "$param_old_mode"
}
param_write_same() {
    printf '%s' "$2" > "$param_new/$1" || return 1
    printf '%s' "$2" > "$param_old/$1" || return 1
    param_read_same "$1"
}
param_modinfo_same() {
    $B modinfo /lib/modules/lunar_params.ko > /tmp/modinfo-new || return 1
    $B modinfo /lib/modules/lunar_params_old.ko > /tmp/modinfo-old || return 1
    $B grep '^parm' /tmp/modinfo-new > /tmp/params-new || return 1
    $B grep '^parm' /tmp/modinfo-old > /tmp/params-old || return 1
    $B cmp /tmp/params-new /tmp/params-old
}
for param_module in lunar_params lunar_params_old; do
    $B rmmod "$param_module" 2>/dev/null
    param_check "$param_module.load" $B insmod "/lib/modules/$param_module.ko"
done
param_new=/sys/module/lunar_params/parameters
param_old=/sys/module/lunar_params_old/parameters
for param_name in flag signed_value unsigned_value long_value ulong_value text callback values; do
    param_check "$param_name.initial" param_read_same "$param_name"
    param_check "$param_name.mode" param_mode_same "$param_name"
done
# trace_printk!() from lunar_params' init: the text, after the "<function>: " prefix.
$B mount -t tracefs nodev /sys/kernel/tracing 2>/dev/null
param_check trace_printk $B grep -q ': lunar_params trace_printk uint=12 $' /sys/kernel/tracing/trace
param_same charp.guard.initial "$(cat /proc/lunar_params/text)" "$(cat "$param_old/text")"
# Check modinfo's parameter strings and order, independently of module descriptions.
param_check modinfo param_modinfo_same
for param_round in 1 2 3; do
    for param_pair in flag:N signed_value:-25 unsigned_value:25 long_value:-45 ulong_value:45 text:replacement callback:29 values:5,6 values:7,8,9,10; do
        param_name=${param_pair%%:*}; param_value=${param_pair#*:}
        param_check "$param_name.write.$param_round" param_write_same "$param_name" "$param_value"
        if [ "$param_name" = text ]; then
            param_same "charp.guard.$param_round" "$(cat /proc/lunar_params/text)" "$param_value"
        fi
    done
done
# An array takes at most four elements; a fifth is refused, after the first four are set (C).
param_check values.toolong.status test "$( { printf 1,2,3,4,5 > "$param_new/values"; } 2>&1; echo $?)" = "$( { printf 1,2,3,4,5 > "$param_old/values"; } 2>&1; echo $?)"
param_check values.toolong.value param_read_same values
for param_name in flag signed_value unsigned_value long_value ulong_value callback values; do
    param_new_error=$( { printf invalid > "$param_new/$param_name"; } 2>&1 ); param_new_status=$?
    param_old_error=$( { printf invalid > "$param_old/$param_name"; } 2>&1 ); param_old_status=$?
    param_same "$param_name.invalid.status" "$param_new_status" "$param_old_status"
    case "$param_new_status:$param_new_error:$param_old_error" in
        0:*) param_check "$param_name.invalid.errno" false;;
        *'Invalid argument'*'Invalid argument'*) param_check "$param_name.invalid.errno" true;;
        *) param_check "$param_name.invalid.errno" false;;
    esac
done
for param_module in lunar_params lunar_params_old; do
    param_check "$param_module.unload" $B rmmod "$param_module"
    param_check "$param_module.noarg" $B insmod "/lib/modules/$param_module.ko" flag
    param_check "$param_module.noarg.value" test "$(cat "/sys/module/$param_module/parameters/flag")" = Y
    param_check "$param_module.final.unload" $B rmmod "$param_module"
done
echo "PARAM test total=$param_checks failures=$param_failures"
test "$param_failures" -eq 0
