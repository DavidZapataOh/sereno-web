# Builds a workspace binary for Amazon Linux 2023 on arm64: the glibc of the Lambda
# provided.al2023 runtime and of the host AMI. Every input is pinned so that the same commit
# gives the same bytes: base image by digest (its dnf repositories are locked to that
# release), rustup and cargo-chef by version and SHA-256, the toolchain by rust-toolchain.toml,
# crates by Cargo.lock, and paths and timestamps fixed.
# Build context: the repository root (see al2023.Dockerfile.dockerignore).

FROM public.ecr.aws/amazonlinux/amazonlinux:2023.12.20261102.0@sha256:381352c430f36d8aa6b8b670de06e7e4e5642fe0cb9dbd463bb8d1e79aefc0c7 AS toolchain

ARG RUSTUP_VERSION=1.29.2
ARG RUSTUP_SHA256=a9c168dbea81a84671c6b7a5c1795cb0eb699020110d107ddfca427bd797e697
# cargo-chef builds the dependencies in a layer of their own, so a commit that changes no manifest
# compiles only the workspace: https://github.com/LukeMathWalker/cargo-chef
ARG CARGO_CHEF_VERSION=0.1.78
ARG CARGO_CHEF_SHA256=cd59b90fce5fa84c4189648fec33404ec5491791eebdb812df5e7fca8336408d

ENV RUSTUP_HOME=/usr/local/rustup \
  CARGO_HOME=/usr/local/cargo \
  PATH=/usr/local/cargo/bin:$PATH

RUN dnf install -y --setopt=install_weak_deps=False gcc zip tar xz \
  && dnf clean all \
  && curl -sSfL -o /tmp/rustup-init \
    "https://static.rust-lang.org/rustup/archive/${RUSTUP_VERSION}/aarch64-unknown-linux-gnu/rustup-init" \
  && echo "${RUSTUP_SHA256}  /tmp/rustup-init" | sha256sum -c - \
  && chmod +x /tmp/rustup-init \
  && /tmp/rustup-init -y --no-modify-path --profile minimal --default-toolchain none \
  && rm /tmp/rustup-init \
  && curl -sSfL -o /tmp/cargo-chef.tar.xz \
    "https://github.com/LukeMathWalker/cargo-chef/releases/download/v${CARGO_CHEF_VERSION}/cargo-chef-aarch64-unknown-linux-musl.tar.xz" \
  && echo "${CARGO_CHEF_SHA256}  /tmp/cargo-chef.tar.xz" | sha256sum -c - \
  && tar -xJf /tmp/cargo-chef.tar.xz -C /tmp \
  && install -m 0755 /tmp/cargo-chef-aarch64-unknown-linux-musl/cargo-chef "${CARGO_HOME}/bin/cargo-chef" \
  && rm -r /tmp/cargo-chef.tar.xz /tmp/cargo-chef-aarch64-unknown-linux-musl

WORKDIR /build
COPY rust-toolchain.toml ./
RUN rustup toolchain install

# The recipe holds only what decides the dependencies (manifests and Cargo.lock), so it, and the cooked
# layer below, change only when they do.
FROM toolchain AS planner
COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY services services
RUN cargo chef prepare --recipe-path recipe.json

FROM toolchain AS builder
ARG PACKAGE
# Cargo features of the package, comma-separated; empty for a release.
ARG FEATURES=""
# The same flags for the dependencies and the package, so cargo reuses what cook built.
ENV SOURCE_DATE_EPOCH=0 \
  CARGO_PROFILE_RELEASE_STRIP=symbols \
  RUSTFLAGS="--remap-path-prefix=/build=. --remap-path-prefix=/usr/local/cargo=/cargo"
COPY --from=planner /build/recipe.json recipe.json
RUN test -n "${PACKAGE}" \
  && cargo chef cook --release --locked -p "${PACKAGE}" ${FEATURES:+--features "${FEATURES}"} --recipe-path recipe.json

COPY Cargo.toml Cargo.lock ./
COPY crates crates
COPY services services
# sqlx checks queries against this instead of a database.
COPY .sqlx .sqlx
# Only the executable stays in this layer; target/ with the dependencies stays in the cooked one.
RUN cargo build --locked --release -p "${PACKAGE}" ${FEATURES:+--features "${FEATURES}"} \
  && install -D -m 0755 "target/release/${PACKAGE}" /out/bin \
  && rm -rf target "${CARGO_HOME}/registry" "${CARGO_HOME}/git"

# A Lambda custom runtime runs the executable named bootstrap at the root of the zip.
# https://docs.aws.amazon.com/lambda/latest/dg/rust-package.html
# zip cannot store times before 1980; -X drops extra attributes (uid, gid, atime).
FROM builder AS lambda-zip
RUN mkdir /lambda \
  && install -m 0755 /out/bin /lambda/bootstrap \
  && TZ=UTC touch -d '1980-01-01 00:00:00' /lambda/bootstrap \
  && cd /lambda \
  && TZ=UTC zip -X -D -q /out/bootstrap.zip bootstrap

FROM scratch AS lambda
COPY --from=lambda-zip /out/bootstrap.zip /bootstrap.zip

# A host release is the bare executable, named after its package (infra/host/build-release.sh).
FROM scratch AS release
ARG PACKAGE
COPY --from=builder /out/bin /${PACKAGE}
