#!/bin/sh
# Install qd (Quick Diff): downloads the latest static build for this machine.
#
#   curl -fsSL https://raw.githubusercontent.com/NavinduNavoda/quick-diff/main/install.sh | sh
#
# Environment:
#   QD_INSTALL_DIR  where to put `qd` (default: ~/.local/bin)
#   QD_VERSION      a release tag such as v0.2.0 (default: the latest release)
#   QD_BASE_URL     download from here instead of GitHub (for testing)
set -eu

REPO="NavinduNavoda/quick-diff"
INSTALL_DIR="${QD_INSTALL_DIR:-$HOME/.local/bin}"

say() { printf 'qd-install: %s\n' "$*" >&2; }
die() { say "error: $*"; exit 1; }

[ "$(uname -s)" = "Linux" ] || die "quickdiff supports Linux only (this is $(uname -s))"

case "$(uname -m)" in
  x86_64 | amd64) target="x86_64-unknown-linux-musl" ;;
  aarch64 | arm64) target="aarch64-unknown-linux-musl" ;;
  *) die "no prebuilt binary for $(uname -m); build from source with: cargo install --git https://github.com/$REPO" ;;
esac

if [ -n "${QD_BASE_URL:-}" ]; then
  base="$QD_BASE_URL"
elif [ -n "${QD_VERSION:-}" ]; then
  base="https://github.com/$REPO/releases/download/$QD_VERSION"
else
  base="https://github.com/$REPO/releases/latest/download"
fi

if command -v curl >/dev/null 2>&1; then
  fetch() { curl -fsSL --retry 3 -o "$2" "$1"; }
elif command -v wget >/dev/null 2>&1; then
  fetch() { wget -q -O "$2" "$1"; }
else
  die "need curl or wget"
fi

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

asset="qd-$target"
say "downloading $asset from $base"
fetch "$base/$asset" "$tmp/qd" || die "download failed: $base/$asset"

if command -v sha256sum >/dev/null 2>&1 && fetch "$base/SHA256SUMS" "$tmp/SHA256SUMS" 2>/dev/null; then
  expected="$(awk -v f="$asset" '$2 == f || $2 == "*" f { print $1 }' "$tmp/SHA256SUMS")"
  actual="$(sha256sum "$tmp/qd" | awk '{ print $1 }')"
  [ -n "$expected" ] || die "no checksum for $asset in SHA256SUMS"
  [ "$expected" = "$actual" ] || die "checksum mismatch for $asset"
  say "checksum ok"
else
  say "skipping checksum verification (sha256sum or SHA256SUMS unavailable)"
fi

mkdir -p "$INSTALL_DIR"
chmod 755 "$tmp/qd"
mv "$tmp/qd" "$INSTALL_DIR/qd"
say "installed $("$INSTALL_DIR/qd" --version 2>/dev/null || echo qd) to $INSTALL_DIR/qd"

case ":$PATH:" in
  *":$INSTALL_DIR:"*) ;;
  *) say "$INSTALL_DIR is not on your PATH; add this to your shell profile:"
     say "  export PATH=\"$INSTALL_DIR:\$PATH\"" ;;
esac
