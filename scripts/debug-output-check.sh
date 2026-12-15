#!/usr/bin/env bash
# Compares the EXPAT_ACCOUNTING_DEBUG and EXPAT_ENTITY_DEBUG output of the
# drop-in library with libexpat 2.11.0's (D-074). Run after
# scripts/xmltest-check.sh, whose release sources, W3C suite and drop-in
# xmlwf it uses: builds a second xmlwf with libexpat itself, parses every
# document of the suite with both programs at the highest levels
# (EXPAT_ACCOUNTING_DEBUG=3, EXPAT_ENTITY_DEBUG=2), once as is and once
# with external entities (-p), and compares what they write to standard
# error. The parser address and the source location (xmlparse.c:N in
# libexpat, file.rs:N in the port) are masked; everything else must be
# identical.
set -euo pipefail
cd "$(dirname "$0")/.."

OUT=${OUT:-target/xmltest}
CC=${CC:-cc}
EXPAT_SRC=${EXPAT_SRC:-$OUT/expat-2.11.0}
EXPAT_SRC=$(cd "$EXPAT_SRC" && pwd)
XMLTS_ZIP=${XMLTS_ZIP:-$OUT/xmlts.zip}
dropin_xmlwf=$PWD/$OUT/xmlwf
c_xmlwf=$PWD/$OUT/xmlwf-libexpat
[ -x "$dropin_xmlwf" ] || { echo "debug-output-check: run scripts/xmltest-check.sh first" >&2; exit 1; }

# libexpat's xmlwf with libexpat's own parser, as its build makes it.
"$CC" -O1 -w -DHAVE_EXPAT_CONFIG_H "-I$EXPAT_SRC" "-I$EXPAT_SRC/lib" \
  "$EXPAT_SRC"/lib/xmlparse.c "$EXPAT_SRC"/lib/xmlrole.c "$EXPAT_SRC"/lib/xmltok.c \
  "$EXPAT_SRC"/lib/xcs.c "$EXPAT_SRC"/lib/random_arc4random.c \
  "$EXPAT_SRC"/lib/random_arc4random_buf.c "$EXPAT_SRC"/lib/random_dev_urandom.c \
  "$EXPAT_SRC"/lib/random_getentropy.c "$EXPAT_SRC"/lib/random_getrandom.c \
  "$EXPAT_SRC"/xmlwf/xmlwf.c "$EXPAT_SRC"/xmlwf/xmlfile.c \
  "$EXPAT_SRC"/xmlwf/codepage.c "$EXPAT_SRC"/xmlwf/unixfilemap.c \
  -lm -o "$c_xmlwf"
"$c_xmlwf" -v | head -n 1

work=$PWD/$OUT/debug-run
rm -rf "$work"
mkdir -p "$work"
unzip -q "$XMLTS_ZIP" -d "$work"

mask() {
  sed -E 's/\(0x[0-9a-f]+\)/(PARSER)/; s/ \((xmlparse\.c|[a-z_/]+\.rs):[0-9]+\)$/ (SOURCE)/; s/, (xmlparse\.c|[a-z_/]+\.rs):[0-9]+\)/, SOURCE)/'
}

run() { # program flags file
  (cd "$(dirname "$3")" && EXPAT_ACCOUNTING_DEBUG=3 EXPAT_ENTITY_DEBUG=2 \
    timeout 20 "$1" $2 "$(basename "$3")" 2>&1 >/dev/null | mask) || true
}

checked=0
lines=0
differing=0
while IFS= read -r f; do
  for flags in "" "-p"; do
    run "$c_xmlwf" "$flags" "$f" > "$work/expected.txt"
    run "$dropin_xmlwf" "$flags" "$f" > "$work/actual.txt"
    checked=$((checked + 1))
    lines=$((lines + $(wc -l < "$work/expected.txt")))
    if ! cmp -s "$work/expected.txt" "$work/actual.txt"; then
      differing=$((differing + 1))
      echo "debug-output-check: differs: xmlwf $flags ${f#"$work"/}" >&2
      diff "$work/expected.txt" "$work/actual.txt" | head -n 10 >&2 || true
    fi
  done
done < <(find "$work" -name '*.xml' | sort)

if [ "$differing" -ne 0 ]; then
  echo "debug-output-check: $differing of $checked runs differ" >&2
  exit 1
fi
echo "debug-output-check: $checked runs, $lines lines of debug output, identical to libexpat's apart from parser address and source location"
