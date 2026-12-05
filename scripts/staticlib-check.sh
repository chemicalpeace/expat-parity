#!/bin/sh
# Usage: scripts/staticlib-check.sh
# Builds the static library for the host, checks that it exports every Expat
# function CPython's pyexpat calls (crates/expat-capi/tests/pyexpat-symbols.txt),
# and links and runs crates/expat-capi/tests/c/staticlib_check.c against it.
set -eu
cd "$(dirname "$0")/.."

host=$(rustc -vV | sed -n 's/^host: //p')
out=target/staticlib/$host
list=crates/expat-capi/tests/pyexpat-symbols.txt
OUT=$out scripts/build-staticlib.sh "$host"
work=$out/check
mkdir -p "$work"

${NM:-nm} -g "$out/lib/libexpat.a" 2>/dev/null \
  | awk '$2 == "T" { sub(/^_/, "", $3); print $3 }' | sort -u > "$work/exported.txt"
sort -u "$list" > "$work/required.txt"
comm -23 "$work/required.txt" "$work/exported.txt" > "$work/missing.txt"
if [ -s "$work/missing.txt" ]; then
  echo "staticlib-check: pyexpat symbols missing from libexpat.a:" >&2
  cat "$work/missing.txt" >&2
  exit 1
fi
echo "staticlib-check: $(wc -l < "$work/required.txt" | tr -d ' ') pyexpat symbols exported"

# pyexpat is compiled with CPython's expat_config.h (XML_DTD, XML_GE 1) and
# calls names that libexpat 2.10.0's header marks deprecated.
{
  printf '#define XML_DTD\n#define XML_GE 1\n#include <expat.h>\n\n'
  printf '#pragma GCC diagnostic ignored "-Wdeprecated-declarations"\n\n'
  printf 'void (*const pyexpat_symbols[])(void) = {\n'
  sed 's/.*/    (void (*)(void))&,/' "$list"
  printf '};\nconst unsigned pyexpat_symbol_count\n'
  printf '    = sizeof pyexpat_symbols / sizeof pyexpat_symbols[0];\n'
} > "$work/symbols.c"
native=$(sed -n 's/^Libs.private: //p' "$out/lib/pkgconfig/expat.pc")
# shellcheck disable=SC2086
${CC:-cc} -std=c11 -Wall -Wextra -Werror -I "$out/include" \
  crates/expat-capi/tests/c/staticlib_check.c "$work/symbols.c" \
  "$out/lib/libexpat.a" $native -o "$work/staticlib-check"
"$work/staticlib-check"
