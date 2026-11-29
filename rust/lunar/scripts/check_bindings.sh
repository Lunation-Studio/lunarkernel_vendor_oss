#!/bin/sh
# SPDX-License-Identifier: GPL-2.0
#
# check_bindings.sh <lunar generated .rs> <bindings crate generated .rs>...
#
# Fails when an item that bindgen generated for the lunar crate has the name of
# an item of the bindings crate. The lunar bindings module does
# "pub use ::bindings::*;", and a local item silently shadows a glob import of
# the same name, so a duplicate would become a second, different type or
# function. bindgen's own support types (__Bindgen*, __Incomplete*) are
# generated into every file and are not counted.

set -e

[ $# -ge 2 ] || { echo "usage: $0 <lunar .rs> <bindings .rs>..." >&2; exit 2; }

lunar=$1
shift

# Prints the names of the items that a bindgen output defines at the top level
# or inside an extern block: struct, union, enum, type, const, static and fn.
# Methods in impl blocks and struct fields are skipped. Items are recognised by
# brace depth (string and character literals do not count), so one-line blocks
# such as "impl<T> Copy for X<T> {}" do not hide the lines after them.
names() {
	awk '
	{
		line = $0
		code = line
		gsub(/"([^"\\]|\\.)*"/, "", code)
		gsub(/'"'"'([^'"'"'\\]|\\.)'"'"'/, "", code)
		opens = gsub(/\{/, "{", code)
		closes = gsub(/\}/, "}", code)
		before = depth
		depth += opens - closes
		if (before == 0 && line ~ /^extern "C" \{/) {
			ext = 1
			next
		}
		if (before == 0)
			ext = 0
		if (before == 0) {
			if (line !~ /^pub (struct|union|enum|type|const|static|fn) /)
				next
			sub(/^pub /, "", line)
		} else if (before == 1 && ext) {
			if (line !~ /^    pub (fn|static) /)
				next
			sub(/^    pub /, "", line)
		} else {
			next
		}
		sub(/^(struct|union|enum|type|const|static|fn) +/, "", line)
		sub(/^mut +/, "", line)
		match(line, /^[A-Za-z_][A-Za-z0-9_]*/)
		if (RLENGTH > 0)
			print substr(line, 1, RLENGTH)
	}
	END {
		if (depth != 0) {
			print "check_bindings.sh: unbalanced braces in " FILENAME > "/dev/stderr"
			exit 1
		}
	}' "$1"
}

# collect <out> <file>...: the names of all files, without bindgen's own
# support types, sorted.
collect() {
	out=$1
	shift
	: > "$out.raw"
	for f in "$@"; do
		names "$f" >> "$out.raw"
	done
	{ grep -Ev '^__(Bindgen|Incomplete)' "$out.raw" || true; } | sort -u > "$out"
}

tmp=$(mktemp -d)
trap 'rm -rf "$tmp"' EXIT

collect "$tmp/lunar" "$lunar"
collect "$tmp/bindings" "$@"

if [ ! -s "$tmp/lunar" ]; then
	echo "$lunar: bindgen generated no items" >&2
	exit 1
fi

dups=$(comm -12 "$tmp/lunar" "$tmp/bindings")
if [ -n "$dups" ]; then
	echo "$lunar: these names already exist in the bindings crate:" $dups >&2
	echo "remove them from lunar/rust/lunar/bindgen_allowlist or helpers.h and use the bindings crate" >&2
	exit 1
fi
