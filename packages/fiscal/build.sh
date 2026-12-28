#!/usr/bin/env bash
# Compiles the tax engine for the browser into pkg/.
set -euo pipefail
cd "$(dirname "$0")"

# Vercel's build image has no Rust. rust-toolchain.toml says which one.
if ! command -v rustup >/dev/null; then
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs |
    sh -s -- -y --profile minimal --default-toolchain none
  # shellcheck source=/dev/null
  . "$HOME/.cargo/env"
fi
rustup target add wasm32-unknown-unknown

wasm-pack build ../../crates/fiscal-wasm --profile browser --target web \
  --no-pack --out-dir ../../packages/fiscal/pkg -- --locked
