FROM gcr.io/oss-fuzz-base/base-builder-rust:v1
# The crates need a newer rustc than the image's pinned nightly.
RUN rustup toolchain install nightly --profile minimal
COPY . $SRC/expat-parity
WORKDIR $SRC/expat-parity
COPY .clusterfuzzlite/build.sh $SRC/
