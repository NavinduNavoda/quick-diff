#!/usr/bin/env bash
# Build the release binaries: native (lto) plus static musl for x86_64 and
# aarch64. The musl builds need cargo-zigbuild and zig on PATH:
#   cargo install cargo-zigbuild && pip install ziglang
#   rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
set -euo pipefail
cd "$(dirname "$0")/.."
cargo build --release
mkdir -p dist
cp target/release/quickdiff dist/quickdiff-native
for t in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
  cargo zigbuild --release --target "$t"
  cp "target/$t/release/quickdiff" "dist/quickdiff-$t"
done
ls -la dist
