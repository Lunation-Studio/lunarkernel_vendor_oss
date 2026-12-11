#!/bin/bash
# SPDX-License-Identifier: GPL-2.0-only
# Environment: LUNAR_PROJECT selects the configuration repository.
# Usage: run.sh BUILD_ID OUTPUT_DIR
#
# Boots BUILD_ID once per case with `lunar qemu run` and checks which SoC
# name the start of the built-in WALT finds on the SoC bus, and whether it
# binds get_hw_version_platform. BUILD_ID is a build of a profile with
# sched/walt and tests/sched/walt_start built in and tests/platform/socinfo
# as a module (test/gki-android16-6.12-walt-start,
# test/gki-android17-6.18-walt-start). When the build also has hwid.ko (the hwid
# stand-in of the Xiaomi member, with the Xiaomi WALT built in), the cases
# check the hwid lookup too. Every case boots the same Image: the start runs
# once per boot.
#
# BUILD_REPO (required) supplies lunar. LUNAR_PROJECT selects the project;
# LUNAR_RUNNER (default host) selects the runner. Each case writes
# OUTPUT_DIR/<case>/qemu.{json,log}; the exit code is 0 when every case
# passes, 1 when one fails and 2 for a missing input.
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
vendor=$(cd -- "$here/../../../.." && pwd)
if [ $# != 2 ]; then
	echo "usage: run.sh BUILD_ID OUTPUT_DIR" >&2
	exit 2
fi
id=$1
out=$2
build=${BUILD_REPO:-}
if [ -z "$build" ]; then
	echo "run.sh: set BUILD_REPO to the build repository" >&2
	exit 2
fi
lunar=$build/target/release/lunar
if [ ! -f "$build/scripts/env.sh" ] || [ ! -x "$lunar" ]; then
	echo "run.sh: no built lunar in $build (set BUILD_REPO)" >&2
	exit 2
fi
build=$(cd -- "$build" && pwd)
lunar=$build/target/release/lunar
runner=${LUNAR_RUNNER:-host}
# Default: the project (configuration) repository next to the build repository.
project=${LUNAR_PROJECT:-}
[ -n "$project" ] || for project in "$(dirname -- "$build")"/lunarkernel_config_*; do break; done
# shellcheck source=/dev/null
source "$build/scripts/env.sh"
export LUNAR_HOME=${LUNAR_HOME:-$project/.lunar}
dist=$LUNAR_HOME/dist/$id
mkdir -p "$out"
out=$(cd -- "$out" && pwd)

python3 -I "$here/soc_names.py" "$vendor/sched/walt" || exit 1
if [ ! -f "$dist/modules/socinfo.ko" ]; then
	echo "run.sh: $dist/modules/socinfo.ko is missing" >&2
	exit 2
fi
hwid=0
if [ -f "$dist/modules/hwid.ko" ]; then
	hwid=1
fi

# name|socinfo parameters (- = not loaded)|hwid parameters (- = not loaded)|SoC WALT must take (- = none)
cases=(
	"canoe|machine=CANOE|project=1|CANOE"
	"canoep|machine=CANOEP|project=0|CANOEP"
	"pineapple|machine=PINEAPPLE|-|PINEAPPLE"
	"unknown|machine=LUNARTEST|project=1|-"
	"family|machine=CANOE family=jep106:0070|project=1|-"
	"no_machine|machine=|project=1|-"
	"none|-|-|-"
)
defaults="sched_walt: no known SoC device yet; SoC defaults unless one registers before WALT initializes"
no_hwid="sched_walt: hwid unavailable, using default midpoint frequency"
failed=0

for entry in "${cases[@]}"; do
	IFS='|' read -r name soc_args hwid_args soc <<<"$entry"
	dir=$out/$name
	mkdir -p "$dir"
	section=$dir/section.sh
	{
		if [ "$soc_args" != - ]; then
			echo "insmod /lib/modules/socinfo.ko $soc_args"
			echo 'echo "WALTCASE insmod socinfo rc=$?"'
		fi
		if [ "$hwid" = 1 ] && [ "$hwid_args" != - ]; then
			echo "insmod /lib/modules/hwid.ko $hwid_args"
			echo 'echo "WALTCASE insmod hwid rc=$?"'
		fi
		echo 'echo start > /proc/lunar_test_walt_start'
		echo 'echo "WALTCASE start rc=$?"'
		echo "dmesg | grep -E 'sched_walt: |socinfo: |lunar_test_walt_start: |lunar: builtin' | sed -E -e 's/^(\\[[^]]*\\])+ *//' -e 's/^/WALTCASE log /'"
		echo "echo \"WALTCASE warnings \$(dmesg | grep -c -E 'WARNING:|BUG:|Oops|Call trace:')\""
		echo 'echo "WALTCASE end"'
	} >"$section"
	defer=(--defer-module socinfo.ko)
	if [ "$hwid" = 1 ]; then
		defer+=(--defer-module hwid.ko)
	fi
	rc=0
	"$lunar" --project "$project" --runner "$runner" --json qemu run "$id" \
		--section "$section" "${defer[@]}" \
		--cmdline android_arch_task_struct_size=1024 --out "$dir" \
		>"$dir/lunar.json" 2>"$dir/lunar.err" || rc=$?
	log=$dir/qemu.log
	lines=$(grep -a -o 'WALTCASE .*' "$log" 2>/dev/null | tr -d '\r' || true)
	problems=()
	[ "$rc" = 0 ] || problems+=("lunar qemu run exited with $rc")
	grep -qx 'WALTCASE end' <<<"$lines" || problems+=("the section did not finish")
	grep -qx 'WALTCASE start rc=0' <<<"$lines" || problems+=("the start write failed")
	grep -qx 'WALTCASE warnings 0' <<<"$lines" || problems+=("the kernel logged a warning")
	if grep -q 'WALTCASE insmod .* rc=[1-9]' <<<"$lines"; then
		problems+=("a stand-in module failed to load")
	fi
	if grep -q 'WALTCASE log lunar: builtin replacement' <<<"$lines"; then
		problems+=("the built-in WALT failed to initialize")
	fi
	if [ "$soc" = - ]; then
		grep -qxF "WALTCASE log $defaults" <<<"$lines" || problems+=("no defaults warning")
		if grep -q 'WALTCASE log sched_walt: SoC ' <<<"$lines"; then
			problems+=("took a SoC name")
		fi
	else
		grep -qxF "WALTCASE log sched_walt: SoC $soc" <<<"$lines" || problems+=("did not take SoC $soc")
		if grep -q 'WALTCASE log sched_walt: SoC ' <<<"$(grep -vxF "WALTCASE log sched_walt: SoC $soc" <<<"$lines")"; then
			problems+=("took another SoC name too")
		fi
		if grep -qxF "WALTCASE log $defaults" <<<"$lines"; then
			problems+=("also warned about the defaults")
		fi
	fi
	if [ "$hwid" = 1 ]; then
		if [ "$hwid_args" = - ]; then
			grep -qF "$no_hwid" <<<"$lines" || problems+=("no hwid warning without hwid.ko")
		elif grep -qF "$no_hwid" <<<"$lines"; then
			problems+=("did not bind get_hw_version_platform of hwid.ko")
		fi
	fi
	if [ ${#problems[@]} = 0 ]; then
		echo "PASS $name"
	else
		failed=1
		printf 'FAIL %s: %s\n' "$name" "$(IFS=';'; echo "${problems[*]}")"
	fi
done
exit "$failed"
