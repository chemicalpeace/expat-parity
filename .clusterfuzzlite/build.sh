#!/bin/bash -eu
# Builds the cargo-fuzz targets of fuzz/ for ClusterFuzzLite (D-071).
# The repository pins a stable toolchain; cargo-fuzz needs the nightly
# toolchain that the base-builder-rust image provides.
rm -f rust-toolchain.toml
cd fuzz
cargo fuzz build -O
for target in $(cargo fuzz list); do
  cp "target/x86_64-unknown-linux-gnu/release/$target" "$OUT/"
  # Same limits as scripts/fuzz-smoke.sh.
  printf '[libfuzzer]\nmax_len = 65536\nrss_limit_mb = 2048\n' > "$OUT/$target.options"
  if [ -d "corpus/$target" ]; then
    (cd "corpus/$target" && zip -q -r "$OUT/${target}_seed_corpus.zip" .)
  fi
done
