#!/bin/sh
# Usage: scripts/native-static-libs.sh [TARGET]
# Prints the native libraries a C program links after a Rust static library
# for TARGET (default: the host), as rustc reports them.
set -eu
target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
dir=$(mktemp -d "${TMPDIR:-/tmp}/native-static-libs.XXXXXX")
trap 'rm -rf "$dir"' EXIT
probe=$(printf '' | rustc --edition 2024 --crate-type staticlib --crate-name native_libs \
  --target "$target" --print native-static-libs -o "$dir/native-libs.a" - 2>&1) || {
  printf '%s\n' "$probe" >&2
  exit 1
}
printf '%s\n' "$probe" | sed -n 's/.*native-static-libs: //p'
