#!/bin/sh
# Usage: scripts/staticlib-check.sh
# Builds the static library for the host and links
# crates/expat-capi/tests/c/staticlib_check.c against it through the installed
# header, with a table of every Expat function CPython's pyexpat calls
# (crates/expat-capi/tests/pyexpat-symbols.txt), so a missing one fails the
# link; then runs it.
set -eu
cd "$(dirname "$0")/.."

version=$(rustc -vV)
host=$(printf '%s\n' "$version" | sed -n 's/^host: //p')
out=target/staticlib/$host
list=crates/expat-capi/tests/pyexpat-symbols.txt
OUT=$out scripts/build-staticlib.sh "$host"
work=$out/check
mkdir -p "$work"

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
flags=$(printf '%s\n' "$native" | tr ' ' '\n')
set --
while IFS= read -r flag; do
  if [ -n "$flag" ]; then set -- "$@" "$flag"; fi
done <<EOF
$flags
EOF
"${CC:-cc}" -std=c11 -Wall -Wextra -Werror -I "$out/include" \
  crates/expat-capi/tests/c/staticlib_check.c "$work/symbols.c" \
  "$out/lib/libexpat.a" "$@" -o "$work/staticlib-check"
"$work/staticlib-check"
