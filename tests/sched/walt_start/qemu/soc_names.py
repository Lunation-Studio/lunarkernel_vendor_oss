#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-2.0-only
"""Check that the SoC table of the built-in WALT start holds every name WALT tunes for.

Usage: soc_names.py WALT_DIR

The built-in form of sched/walt reads the SoC name from the SoC bus
through the table walt_socs in walt.c, which must list every byte string
that the SoC tables config/policy.rs and smart_freq/policy.rs match: a
missing one would give that SoC the defaults without a warning. Comments are
ignored, so an entry or a match arm that is commented out does not count
(code under #if 0 still does). The table matches whole names only, so a
prefix compare (starts_with, ends_with, strip_prefix, strip_suffix,
contains) is an error.
Exit 0 when the two sets are equal, 1 otherwise.
"""

import pathlib
import re
import sys

# A whole-name match arm of the Rust SoC table: a byte string literal.
RUST_EXACT = re.compile(r'\bb"([^"]*)"')
# A Rust compare that the table cannot express.
RUST_PARTIAL = re.compile(r'\.(?:starts_with|ends_with|strip_prefix|strip_suffix|contains)\s*\(')


def code(path: pathlib.Path) -> str:
    """The text of a C or Rust source without its comments."""
    text = re.sub(r"/\*.*?\*/", " ", path.read_text(), flags=re.S)
    return re.sub(r"//[^\n]*", " ", text)


def main() -> int:
    walt = pathlib.Path(sys.argv[1])
    compared = set()
    problems = []
    for table in ("config/policy.rs", "smart_freq/policy.rs"):
        text = code(walt / table)
        compared |= set(RUST_EXACT.findall(text))
        problems += [f"{table}: partial compare: {m.group(0)}" for m in RUST_PARTIAL.finditer(text)]
    table = re.search(r"walt_socs\[\]\s*=\s*\{(.*?)\n\};", code(walt / "walt.c"), re.S)
    if not table:
        print("soc_names: walt_socs not found in walt.c")
        return 1
    listed = re.findall(r'WALT_SOC\(\s*"([^"]*)"\s*\)', table.group(1))
    if len(listed) != len(set(listed)):
        problems.append(f"listed twice: {sorted({n for n in listed if listed.count(n) > 1})}")
    if compared - set(listed):
        problems.append(f"compared but not in walt_socs: {sorted(compared - set(listed))}")
    if set(listed) - compared:
        problems.append(f"in walt_socs but never compared: {sorted(set(listed) - compared)}")
    for problem in problems:
        print(f"soc_names: {problem}")
    if not problems:
        print(f"soc_names: {len(listed)} names, walt_socs matches the comparisons")
    return 1 if problems else 0


if __name__ == "__main__":
    sys.exit(main())
