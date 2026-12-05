#!/bin/sh
# Usage: scripts/native-static-libs.sh [TARGET]
# Prints, one per line, the native libraries a C program links after a Rust
# static library for TARGET (default: the host), as rustc reports them.
set -eu
cd "$(dirname "$0")/.."

version=$(rustc -vV)
host=$(printf '%s\n' "$version" | sed -n 's/^host: //p')
target=${1:-$host}
dir=target/native-static-libs/$target
mkdir -p "$dir"
probe=$(printf '' | rustc --edition 2024 --crate-type staticlib --crate-name native_libs \
  --target "$target" --print native-static-libs -o "$dir/native-libs.a" - 2>&1) || {
  printf '%s\n' "$probe" >&2
  exit 1
}
libs=$(printf '%s\n' "$probe" | sed -n 's/.*native-static-libs: //p')
printf '%s\n' "$libs" | tr ' ' '\n'
