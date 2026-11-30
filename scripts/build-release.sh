#!/usr/bin/env bash
# Build the release assets: static (musl) `qd` binaries for x86_64 and aarch64,
# plus SHA256SUMS. Needs cargo-zigbuild and zig on PATH:
#   cargo install cargo-zigbuild && pip install ziglang
#   rustup target add x86_64-unknown-linux-musl aarch64-unknown-linux-musl
set -euo pipefail
cd "$(dirname "$0")/.."
rm -rf dist && mkdir -p dist
for t in x86_64-unknown-linux-musl aarch64-unknown-linux-musl; do
  cargo zigbuild --release --target "$t"
  cp "target/$t/release/qd" "dist/qd-$t"
done
(cd dist && sha256sum qd-* > SHA256SUMS)
ls -la dist
