#!/usr/bin/env bash
# Compiles the tax engine for the browser into pkg/, as
# https://wasm-bindgen.github.io/wasm-bindgen/reference/cli.html says. What it
# downloads ends up in people's browsers, so each tool goes by its SHA-256.
set -euo pipefail
cd "$(dirname "$0")"
root=$(cd ../.. && pwd)
tools=$PWD/node_modules/.cache/tools
mkdir -p "$tools"

# fetch <url> <sha256> <file>
fetch() {
  curl --proto '=https' --tlsv1.2 -sSfL -o "$3" "$1"
  echo "$2  $3" | shasum -a 256 -c - >&2
}

# Vercel's build image has no Rust.
if ! command -v rustup >/dev/null; then
  fetch https://static.rust-lang.org/rustup/archive/1.29.2/x86_64-unknown-linux-gnu/rustup-init \
    5be191e8c70a5007074254cb74d78dbfdd25cd5a61c27de7b8e5410122ec24f4 "$tools/rustup-init"
  chmod +x "$tools/rustup-init"
  "$tools/rustup-init" -y --no-modify-path --profile minimal --default-toolchain none
  # shellcheck source=/dev/null
  . "$HOME/.cargo/env"
fi
# The one of rust-toolchain.toml.
rustup toolchain install
rustup target add wasm32-unknown-unknown

# The same version as the crate: Cargo.toml and this change together.
version=0.2.130
case "$(uname -sm)" in
  "Linux x86_64")
    platform=x86_64-unknown-linux-musl
    sha256=9687f3bb551b9f66f37ed32a40d7913a00f7962db653054e56857bc306c3227f
    ;;
  "Darwin arm64")
    platform=aarch64-apple-darwin
    sha256=b90ddb9357f584b1af897d58ad77e4cce2b48fc17e2a967bc249a87f72809444
    ;;
  *)
    echo "no wasm-bindgen is known for $(uname -sm)" >&2
    exit 1
    ;;
esac
bindgen=$tools/wasm-bindgen-$version-$platform
if [ ! -x "$bindgen/wasm-bindgen" ]; then
  fetch "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/$version/wasm-bindgen-$version-$platform.tar.gz" \
    "$sha256" "$tools/wasm-bindgen.tar.gz"
  tar -xzf "$tools/wasm-bindgen.tar.gz" -C "$tools"
fi

target=${CARGO_TARGET_DIR:-$root/target}
# Panics name their file: without the paths of the machine.
RUSTFLAGS="--remap-path-prefix=$root=."
RUSTFLAGS+=" --remap-path-prefix=${CARGO_HOME:-$HOME/.cargo}=/cargo"
RUSTFLAGS+=" --remap-path-prefix=$(rustc --print sysroot)=/rust"
export RUSTFLAGS
cargo build --locked --manifest-path "$root/Cargo.toml" -p fiscal-wasm \
  --profile browser --target wasm32-unknown-unknown
rm -rf pkg
"$bindgen/wasm-bindgen" --target web --remove-name-section --out-dir pkg \
  "$target/wasm32-unknown-unknown/browser/fiscal_wasm.wasm"
