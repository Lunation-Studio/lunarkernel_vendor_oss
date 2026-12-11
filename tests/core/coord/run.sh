#!/bin/bash
# SPDX-License-Identifier: GPL-2.0-only
# Environment: LUNAR_PROJECT selects the configuration repository.
# usage: run.sh BUILD_ID OUT [deferred|loaded]
# Runs the coord client in QEMU on a build of a ...-core profile (see README.md).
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
id=${1:?build id}; out=${2:?output directory}; mode=${3:-deferred}
case "$mode" in
  # The boot check leaves the module to the module section of the client.
  deferred) defer=(--defer-module lunar_coord_mod.ko);;
  # The boot check loads the module; the client unloads it where it must be absent.
  loaded) defer=();;
  *) echo "unknown mode: $mode" >&2; exit 2;;
esac
# Default: the project (configuration) repository next to the build repository.
project=${LUNAR_PROJECT:-}
[ -n "$project" ] || for project in "$(dirname -- "$build")"/lunarkernel_config_*; do break; done
source "$build/scripts/env.sh"
export LUNAR_HOME=${LUNAR_HOME:-$project/.lunar}
lunar=${LUNAR_BIN:-$build/target/release/lunar}
mkdir -p "$out"; out=$(cd -- "$out" && pwd)
bash "$vendor/tests/compare/lib/build-nolibc.sh" "$here/qemu/coord_client.c" \
  "$out/coord_client" "$out/nolibc"
"$lunar" --runner host qemu run "$id" --project "$project" --section "$here/qemu/coord-section.sh" \
  --file "$out/coord_client" "${defer[@]}" --extra-timeout 400 --jobs all \
  --out "$out/qemu" > "$out/runner.log" 2>&1 || true
grep -a 'COORD' "$out/qemu/qemu.log" | grep -av 'COORD test .* PASS' || true
grep -aq 'COORD done checks=[1-9][0-9]* failures=0' "$out/qemu/qemu.log"
