# Enclave image for the attested key release smoke test. Every input is pinned so that a rebuild
# from the same commit reproduces PCR0: base image by digest, Debian packages by snapshot date,
# crates by Cargo.lock, timestamps and paths fixed.
# Build context: infra/smoke. Targets: genuine, tampered.

FROM rust:1.99.1-slim-bookworm@sha256:f2c004e3d2d8b547e8cf7ffbc29205385f4e71d23e53e4e383065db5e9f822cd AS builder

# musl-gcc compiles aws-lc for the static musl target. HTTPS: the parent only has egress on 443.
RUN rm -f /etc/apt/sources.list.d/debian.sources \
  && echo 'deb [check-valid-until=no] https://snapshot.debian.org/archive/debian/20261101T000000Z bookworm main' \
    > /etc/apt/sources.list \
  && apt-get update \
  && apt-get install -y --no-install-recommends musl-tools \
  && rm -rf /var/lib/apt/lists/* \
  && rustup target add aarch64-unknown-linux-musl

WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY latency latency
COPY enclave-kms enclave-kms

ENV SOURCE_DATE_EPOCH=0 \
  CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_RUSTFLAGS="--remap-path-prefix=/build=. --remap-path-prefix=/usr/local/cargo=/cargo"
RUN cargo build --locked --release -p smoke-enclave-kms --bins --target aarch64-unknown-linux-musl \
  && touch -d @0 target/aarch64-unknown-linux-musl/release/enclave target/aarch64-unknown-linux-musl/release/host

FROM scratch AS genuine
COPY --from=builder /build/target/aarch64-unknown-linux-musl/release/enclave /enclave
CMD ["/enclave"]

# The genuine image plus one file: a different PCR0 with no test hook in the binary.
FROM genuine AS tampered
COPY enclave-kms/tampered.txt /tampered.txt
