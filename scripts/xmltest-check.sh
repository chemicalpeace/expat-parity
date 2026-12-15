#!/usr/bin/env bash
# Runs libexpat 2.11.0's "run-xmltest" against the drop-in library
# (D-072): builds libexpat's own xmlwf program from the release sources,
# links it against the drop-in shared library (scripts/build-dropin.sh),
# runs tests/xmltest.sh over the W3C XML Conformance Test Suite
# (xmlts20130923, the archive libexpat's build downloads) and compares the
# log with libexpat's tests/xmltest.log.expected, as "make run-xmltest"
# does. The release and the suite are downloaded and checked against their
# SHA-256; set EXPAT_SRC to an extracted expat-2.11.0 directory and
# XMLTS_ZIP to a copy of xmlts20130923.zip instead.
set -euo pipefail
cd "$(dirname "$0")/.."

URL=https://github.com/libexpat/libexpat/releases/download/R_2_11_0/expat-2.11.0.tar.gz
SHA256=b3e3fcbb629e4d357a9cc0af5b146b85959bcf1cefe87e529d2c0a9234be737f
XMLTS_URL=https://www.w3.org/XML/Test/xmlts20130923.zip
XMLTS_SHA256=f9510b3532926e1b4c2e54855b021e4b8a66ec98a5337dcf4ff07e8a41968deb
OUT=${OUT:-target/xmltest}
CC=${CC:-cc}
mkdir -p "$OUT"

if [ -z "${EXPAT_SRC:-}" ]; then
  if [ ! -f "$OUT/expat-2.11.0.tar.gz" ]; then
    curl -sSfL --retry 3 -o "$OUT/expat.part" "$URL"
    mv "$OUT/expat.part" "$OUT/expat-2.11.0.tar.gz"
  fi
  echo "$SHA256  $OUT/expat-2.11.0.tar.gz" | sha256sum -c -
  rm -rf "$OUT/expat-2.11.0"
  tar -xzf "$OUT/expat-2.11.0.tar.gz" -C "$OUT"
  EXPAT_SRC=$OUT/expat-2.11.0
fi
EXPAT_SRC=$(cd "$EXPAT_SRC" && pwd)

if [ -z "${XMLTS_ZIP:-}" ]; then
  if [ ! -f "$OUT/xmlts.zip" ]; then
    curl -sSfL --retry 3 -o "$OUT/xmlts.part" "$XMLTS_URL"
    mv "$OUT/xmlts.part" "$OUT/xmlts.zip"
  fi
  echo "$XMLTS_SHA256  $OUT/xmlts.zip" | sha256sum -c -
  XMLTS_ZIP=$OUT/xmlts.zip
fi

OUT_DROPIN=$OUT/dropin TARGET_DIR=target/dropin-build scripts/build-dropin.sh
inc=$PWD/$OUT/dropin/include
libdir=$PWD/$OUT/dropin/lib

# xmlwf as libexpat's build makes it: its own sources plus the xcs string
# helpers from lib/ (plain C, not part of the parser), with the release's
# expat_config.h, but expat.h from the drop-in and no libexpat object.
"$CC" -O1 -w -DHAVE_EXPAT_CONFIG_H "-I$inc" "-I$EXPAT_SRC" \
  -iquote "$EXPAT_SRC/lib" \
  "$EXPAT_SRC/lib/xcs.c" "$EXPAT_SRC/xmlwf/xmlwf.c" \
  "$EXPAT_SRC/xmlwf/xmlfile.c" "$EXPAT_SRC/xmlwf/codepage.c" \
  "$EXPAT_SRC/xmlwf/unixfilemap.c" \
  "-L$libdir" -lexpat "-Wl,-rpath,$libdir" -lm -o "$OUT/xmlwf"
# The program must run against the drop-in library, not a system libexpat.
ldd "$OUT/xmlwf" | grep -q "$libdir/libexpat.so.1"
"$OUT/xmlwf" -v | head -n 1

# xmltest.sh reads the suite from tests/xmlconf under the directory it is
# started in and deletes the documents it does not apply, so each run gets
# a fresh copy.
work=$PWD/$OUT/run
rm -rf "$work"
mkdir -p "$work/tests"
unzip -q "$XMLTS_ZIP" -d "$work/tests"
cp "$EXPAT_SRC/tests/xmltest.sh" "$EXPAT_SRC/tests/udiffer.py" "$work/tests/"
xmlwf=$PWD/$OUT/xmlwf
(cd "$work" && bash tests/xmltest.sh "$xmlwf" > tests/xmltest.log 2>&1) || true
bash "$EXPAT_SRC/fix-xmltest-log.sh" "$work/tests/xmltest.log"
if ! diff -u "$EXPAT_SRC/tests/xmltest.log.expected" "$work/tests/xmltest.log"; then
  echo "xmltest-check: the log differs from libexpat's xmltest.log.expected" >&2
  exit 1
fi
echo "xmltest-check: $(grep '^Passed' "$work/tests/xmltest.log"), $(grep '^Failed' "$work/tests/xmltest.log"), identical to libexpat's expected log"
