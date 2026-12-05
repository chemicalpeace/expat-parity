#!/bin/sh
# Usage: scripts/build-staticlib.sh [TARGET]
# Installs libexpat.a, expat.h, expat_external.h and lib/pkgconfig/expat.pc
# for TARGET (default: the host) under OUT (default: target/staticlib/TARGET).
set -eu
cd "$(dirname "$0")/.."

host=$(rustc -vV | sed -n 's/^host: //p')
target=${1:-$host}
out=${OUT:-target/staticlib/$target}
headers=crates/expat-oracle/vendor/expat/lib

cargo build --locked --release -p expat-capi --target "$target"
rm -rf "$out"
mkdir -p "$out/lib/pkgconfig" "$out/include"
probe=$(printf '' | rustc --edition 2024 --crate-type staticlib --crate-name native_libs \
  --target "$target" --print native-static-libs -o "$out/native-libs.a" - 2>&1) || {
  printf '%s\n' "$probe" >&2
  exit 1
}
rm -f "$out/native-libs.a"
native=$(printf '%s\n' "$probe" | sed -n 's/.*native-static-libs: //p')
version=$(awk '$2 == "define" && $3 ~ /^XML_(MAJOR|MINOR|MICRO)_VERSION$/ { print $4 }' \
  "$headers/expat.h" | paste -sd. -)

cp "target/$target/release/libexpat_capi.a" "$out/lib/libexpat.a"
cp "$headers/expat.h" "$headers/expat_external.h" "$out/include/"
cat > "$out/lib/pkgconfig/expat.pc" <<EOF
prefix=\${pcfiledir}/../..
libdir=\${prefix}/lib
includedir=\${prefix}/include

Name: expat
Description: libexpat-compatible XML parser (expat-parity, Rust)
Version: $version
Libs: -L\${libdir} -lexpat
Libs.private: $native
Cflags: -I\${includedir}
EOF
printf 'build-staticlib: %s (expat %s; link with: %s)\n' "$out" "$version" "$native"
