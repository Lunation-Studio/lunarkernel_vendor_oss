# SPDX-License-Identifier: GPL-2.0-only
# QEMU section of the power/cpufreq_mode test (see ../README.md). The power
# mode comes from the test provider of tests/core/coord; the policies come
# from the deferred fake CPUFreq driver lunar_cpufreq_fake.ko, which the
# section loads, unloads and loads again. Prints "CFM test <name> PASS|FAIL"
# per check and "CFM done checks=<n> failures=<n>" at the end.
B=/bin/busybox
P=/proc/sys/lunar/power/cpufreq_mode
S=/sys/kernel/lunar/power/cpufreq_mode
C=/sys/devices/system/cpu/cpufreq
T=/proc/lunar_coord_test
FAKE=/lib/modules/lunar_cpufreq_fake.ko
checks=0
failures=0

ok() { checks=$((checks + 1)); echo "CFM test $1 PASS"; }
bad() { checks=$((checks + 1)); failures=$((failures + 1)); echo "CFM test $1 FAIL: $2"; }
eq() { if [ "$2" = "$3" ]; then ok "$1"; else bad "$1" "got '$2' want '$3'"; fi; }
nap() { $B sleep 0.1 2>/dev/null || $B sleep 1; }
# Tries "$@" up to 50 times, sleeping 0.1 s after a failure or 1 s if fractional sleep fails.
wait_for() {
  i=0
  while [ $i -lt 50 ]; do
    "$@" && return 0
    nap
    i=$((i + 1))
  done
  return 1
}
stat_of() { $B awk -v k="$1" '$1 == k { print $2 }' $S/stats; }
# stat_is <name> <value>: reads the stat on each call, so that wait_for polls it.
stat_is() { [ "$(stat_of "$1")" = "$2" ]; }
# einval <name> <file> <value>: the write fails with EINVAL.
einval() {
  err=$({ echo "$3" > "$2"; } 2>&1) && { bad "$1" "write accepted"; return; }
  case "$err" in *"Invalid argument"*) ok "$1" ;; *) bad "$1" "error '$err'" ;; esac
}
# tis <policy> <kHz>: the powersave time at that frequency, in ms.
tis() { $B awk -v f="$2" '$1 == f { print $2 }' $S/policy$1/powersave_time_in_state; }
# tis_above <policy> <kHz>: the sum over the frequencies above it.
tis_above() { $B awk -v f="$2" '$1 > f { s += $2 } END { print s + 0 }' $S/policy$1/powersave_time_in_state; }
tis_sum() { tis_above "$1" 0; }
# tis_other <policy> <kHz>: the sum over the other frequencies, from the same read (a read counts
# the open segment up to that moment, so two reads differ).
tis_other() { $B awk -v f="$2" '$1 != f { s += $2 } END { print s + 0 }' $S/policy$1/powersave_time_in_state; }
policies() { for p in $C/policy*; do [ -d "$p" ] && echo "${p##*policy}"; done; }
npolicies() { policies | $B wc -l | $B tr -d ' '; }
report() { echo "$1" > $T; }
# expect_cap <policy> <pct>: the highest table frequency at most max * pct / 100, else the lowest.
expect_cap() {
  max=$(cat $C/policy$1/cpuinfo_max_freq)
  limit=$((max * $2 / 100))
  best=0
  low=0
  for f in $(cat $C/policy$1/scaling_available_frequencies); do
    if [ $low -eq 0 ] || [ $f -lt $low ]; then low=$f; fi
    if [ $f -le $limit ] && [ $f -gt $best ]; then best=$f; fi
  done
  [ $best -eq 0 ] && best=$low
  echo $best
}
caps_are() { # caps_are <pct>|0: every cap_khz and scaling_max_freq as the pct gives, 0 for none
  for n in $(policies); do
    if [ "$1" = 0 ]; then cap_want=0; else cap_want=$(expect_cap $n "$1"); fi
    [ "$(cat $S/policy$n/cap_khz)" = "$cap_want" ] || return 1
    [ "$cap_want" = 0 ] && cap_want=$(cat $C/policy$n/cpuinfo_max_freq)
    [ "$(cat $C/policy$n/scaling_max_freq)" = "$cap_want" ] || return 1
  done
}
check_caps() { # check_caps <name> <pct>|0
  if wait_for caps_are "$2"; then ok "$1"; else
    detail=""
    for n in $(policies); do
      detail="$detail policy$n cap_khz=$(cat $S/policy$n/cap_khz) max=$(cat $C/policy$n/scaling_max_freq)"
    done
    bad "$1" "pct $2:$detail"
  fi
}
cur_is_max() { for n in $(policies); do [ "$(cat $C/policy$n/scaling_cur_freq)" = "$(cat $C/policy$n/scaling_max_freq)" ] || return 1; done; }

echo "CFM-RUN begin"

# Defaults, before any policy exists.
eq default.mode "$(cat $P/mode)" 1
boot_pct=$($B zcat /proc/config.gz 2>/dev/null | $B awk -F= '$1 == "CONFIG_LUNAR_POWER_CPUFREQ_MODE_CAP_PCT" { print $2 }')
if [ -n "$boot_pct" ]; then eq default.pct "$(cat $P/powersave_cap_pct)" "$boot_pct"; else echo "CFM skip default.pct: no /proc/config.gz"; fi
eq default.policies "$(stat_of policies)" 0
eq default.qos_updates "$(stat_of qos_updates)" 0
eq stats.names "$($B awk '{ printf "%s ", $1 }' $S/stats)" "powersave_entries powersave_ms qos_updates qos_errors policies "
eq perm.mode "$($B stat -c %a $P/mode)" 644
eq perm.pct "$($B stat -c %a $P/powersave_cap_pct)" 644
eq perm.stats "$($B stat -c %a $S/stats)" 400

# Writes out of range fail with EINVAL and change nothing.
echo 7 > $P/powersave_cap_pct
for v in 3 -1 abc; do einval "einval.mode.$v" $P/mode "$v"; done
for v in 101 -1; do einval "einval.pct.$v" $P/powersave_cap_pct "$v"; done
eq einval.mode.kept "$(cat $P/mode)" 1
eq einval.pct.kept "$(cat $P/powersave_cap_pct)" 7
echo 0 > $P/powersave_cap_pct

# Load the fake driver: every policy attaches.
insmod $FAKE
npol=$(npolicies)
# The fake driver makes two policies, one when there is only one CPU.
want_pol=2
[ "$(cat /sys/devices/system/cpu/possible)" = 0 ] && want_pol=1
eq attach.driver "$npol" "$want_pol"
if wait_for stat_is policies "$npol"; then ok attach.count; else bad attach.count "policies $(stat_of policies) want $npol"; fi
for n in $(policies); do
  eq "attach.files.$n" "$($B stat -c %a $S/policy$n/cap_khz) $($B stat -c %a $S/policy$n/powersave_time_in_state)" "400 400"
  eq "attach.table.$n" "$($B awk '{ printf "%s ", $1 }' $S/policy$n/powersave_time_in_state)" "$(cat $C/policy$n/scaling_available_frequencies)"
  echo performance > $C/policy$n/scaling_governor
done
check_caps attach.nocap 0
wait_for cur_is_max && ok governor.performance || bad governor.performance "cur is not max"

# Shadow mode in powersave: no cap, the time in state grows at the current frequency.
echo 50 > $P/powersave_cap_pct
report "power_mode powersave"
wait_for stat_is powersave_entries 1 && ok shadow.entry || bad shadow.entry "entries $(stat_of powersave_entries)"
check_caps shadow.nocap 0
$B sleep 1
for n in $(policies); do
  max=$(cat $C/policy$n/cpuinfo_max_freq)
  t=$(tis $n $max)
  if [ "$t" -ge 500 ]; then ok "shadow.tis.$n"; else bad "shadow.tis.$n" "tis at $max is $t ms"; fi
  eq "shadow.tis.other.$n" "$(tis_other $n $max)" 0
done
if [ $failures -gt 0 ]; then
  for n in $(policies); do
    echo "CFM-DIAG policy$n tis: $($B tr '\n' ';' < $S/policy$n/powersave_time_in_state)"
    echo "CFM-DIAG policy$n cpufreq-stats: $($B tr '\n' ';' < $C/policy$n/stats/time_in_state)"
    echo "CFM-DIAG policy$n trans: $(cat $C/policy$n/stats/total_trans) gov $(cat $C/policy$n/scaling_governor) cur $(cat $C/policy$n/scaling_cur_freq)"
  done
fi
ms=$(stat_of powersave_ms)
if [ "$ms" -ge 500 ]; then ok shadow.ms; else bad shadow.ms "powersave_ms $ms"; fi
eq shadow.qos_updates "$(stat_of qos_updates)" 0

# Enforce: the cap applies; the governor runs at it; no time above it.
echo 2 > $P/mode
check_caps enforce.cap50 50
wait_for cur_is_max && ok enforce.cur || bad enforce.cur "cur is not the cap"
eq enforce.qos_updates "$(stat_of qos_updates)" "$npol"
for n in $(policies); do eval "above_$n=$(tis_above $n $(cat $S/policy$n/cap_khz))"; done
$B sleep 1
for n in $(policies); do
  cap=$(cat $S/policy$n/cap_khz)
  eval "before=\$above_$n"
  eq "enforce.above.$n" "$(tis_above $n $cap)" "$before"
  t=$(tis $n $cap)
  if [ "$t" -ge 500 ]; then ok "enforce.tis.$n"; else bad "enforce.tis.$n" "tis at $cap is $t ms"; fi
done
echo 10 > $P/powersave_cap_pct
check_caps enforce.cap10 10
echo 100 > $P/powersave_cap_pct
check_caps enforce.cap100 100
echo 0 > $P/powersave_cap_pct
check_caps enforce.pct0 0
echo 50 > $P/powersave_cap_pct
check_caps enforce.again 50
eq enforce.qos_errors "$(stat_of qos_errors)" 0

# Other power modes: no cap, and the window closes.
for m in balance performance unknown; do
  report "power_mode $m"
  check_caps "other.$m" 0
done
ms=$(stat_of powersave_ms)
$B sleep 1
eq other.ms.stopped "$(stat_of powersave_ms)" "$ms"
report "power_mode powersave"
check_caps back.cap 50
eq back.entries "$(stat_of powersave_entries)" 2

# Mode 0: no cap, no accounting.
echo 0 > $P/mode
check_caps off.nocap 0
ms=$(stat_of powersave_ms)
n0=$(policies | $B head -n 1)
t0=$(tis_sum $n0)
$B sleep 1
eq off.ms.stopped "$(stat_of powersave_ms)" "$ms"
eq off.tis.stopped "$(tis_sum $n0)" "$t0"
echo 2 > $P/mode
check_caps on.cap 50
eq on.entries "$(stat_of powersave_entries)" 3

# Unloading the driver removes every policy (and must not hang); loading it again attaches them
# with the cap in place.
rmmod lunar_cpufreq_fake && ok detach.rmmod || bad detach.rmmod "rmmod failed"
eq detach.policies "$(stat_of policies)" 0
eq detach.dirs "$(ls -d $S/policy* 2>/dev/null | $B wc -l | $B tr -d ' ')" 0
insmod $FAKE
if wait_for stat_is policies "$npol"; then ok reattach.count; else bad reattach.count "policies $(stat_of policies) want $npol"; fi
check_caps reattach.cap 50
report "power_mode unknown"
check_caps reattach.nocap 0
rmmod lunar_cpufreq_fake && ok detach.again || bad detach.again "rmmod failed"
eq detach.again.policies "$(stat_of policies)" 0

# Mode writes racing two loads and unloads of the driver (attach work against removal, probe
# registration against CPUFreq's hotplug lock): nothing hangs and every policy detaches.
# The writer runs until the driver work is done, fails on a write error and leaves its count.
mkdir -p /tmp
rm -f /tmp/cfm-stop /tmp/cfm-writes
( n=0
  while [ ! -e /tmp/cfm-stop ]; do echo $((n % 3)) > $P/mode || exit 1; n=$((n + 1)); done
  echo $n > /tmp/cfm-writes ) &
writer=$!
nap
for r in 1 2; do
  insmod $FAKE
  rmmod lunar_cpufreq_fake && ok "race.rmmod.$r" || bad "race.rmmod.$r" "rmmod failed"
done
: > /tmp/cfm-stop
wait $writer && ok race.writer || bad race.writer "a mode write failed"
writes=$(cat /tmp/cfm-writes 2>/dev/null || echo 0)
if [ "$writes" -ge 3 ]; then ok race.writes; else bad race.writes "$writes writes"; fi
eq race.policies "$(stat_of policies)" 0
eq race.dirs "$(ls -d $S/policy* 2>/dev/null | $B wc -l | $B tr -d ' ')" 0
echo 1 > $P/mode

echo "CFM-RUN stats"
cat $S/stats
echo "CFM-RUN dmesg"
dmesg | grep -i -E "warn|bug:|oops|call trace|cpufreq_mode|lunar-cft" | grep -v "LUNAR-" | tail -40
echo "CFM done checks=$checks failures=$failures"
echo "CFM-RUN end"
