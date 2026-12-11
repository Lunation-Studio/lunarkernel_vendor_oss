#!/bin/bash
# SPDX-License-Identifier: GPL-2.0-only
# Environment: LUNAR_PROJECT selects the configuration repository.
# usage: run.sh BUILD_ID OUT
# Runs the power/cpufreq_mode section in QEMU on a build that has power/cpufreq_mode,
# tests/core/coord and this fixture as a module (see README.md).
set -euo pipefail
here=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)
vendor=$(cd -- "$here/../../.." && pwd)
build=${LUNAR_BUILD_REPO:-}
if [ -z "$build" ]; then
  for d in "$vendor"/../lunarkernel_build_*; do
    if [ -d "$d" ]; then build=$d; break; fi
  done
fi
build=${build:?set LUNAR_BUILD_REPO to the build repository}
id=${1:?build id}; out=${2:?output directory}
# Default: the project (configuration) repository next to the build repository.
project=${LUNAR_PROJECT:-}
[ -n "$project" ] || for project in "$(dirname -- "$build")"/lunarkernel_config_*; do break; done
source "$build/scripts/env.sh"
export LUNAR_HOME=${LUNAR_HOME:-$project/.lunar}
lunar=${LUNAR_BIN:-$build/target/release/lunar}
mkdir -p "$out"; out=$(cd -- "$out" && pwd)
"$lunar" --runner host qemu run "$id" --project "$project" \
  --section "$here/qemu/cpufreq-mode-section.sh" --defer-module lunar_cpufreq_fake.ko \
  --cmdline android_arch_task_struct_size=1024 --extra-timeout 300 --jobs all \
  --out "$out/qemu" > "$out/runner.log" 2>&1 || true
grep -a 'CFM' "$out/qemu/qemu.log" | grep -av 'CFM test .* PASS' || true
grep -aq 'CFM done checks=[1-9][0-9]* failures=0' "$out/qemu/qemu.log"
