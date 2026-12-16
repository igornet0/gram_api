#!/usr/bin/env bash
# Build Linux gram tarball inside Docker (amd64 or arm64).
set -euo pipefail

ARCH="${1:?usage: docker-bundle.sh amd64|arm64}"
case "$ARCH" in
  amd64)
    PLATFORM=linux/amd64
    # qemu-amd64 on Apple Silicon OOMs with high -j
    JOBS="${JOBS:-1}"
    ;;
  arm64)
    PLATFORM=linux/arm64
    JOBS="${JOBS:-$(sysctl -n hw.ncpu 2>/dev/null || nproc 2>/dev/null || echo 2)}"
    ;;
  *)
    echo "ARCH must be amd64 or arm64 (got: $ARCH)" >&2
    exit 1
    ;;
esac

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
TOML="${TOML:-$ROOT/telegram.toml}"
DIST="${DIST:-$ROOT/dist}"
TGLIB_DIR="${TGLIB_DIR:-$(cd "$ROOT/../tglib" && pwd)}"
DOCKER_DIR="$ROOT/build_http_tg/docker"
OUT_DIR="$DIST/docker-$ARCH"

if [[ ! -f "$TOML" ]]; then
  echo "telegram.toml not found at $TOML (set TOML=...)" >&2
  exit 1
fi
if [[ ! -f "$TGLIB_DIR/crates/tglib/Cargo.toml" ]]; then
  echo "tglib not found at $TGLIB_DIR (expected sibling ../tglib, or set TGLIB_DIR=...)" >&2
  exit 1
fi
if ! command -v docker >/dev/null 2>&1; then
  echo "docker is required" >&2
  exit 1
fi

mkdir -p "$OUT_DIR" "$DIST"
rm -rf "${OUT_DIR:?}/"*

echo "Building gram linux/$ARCH via Docker (TDLib compile can take a while)..."
echo "  platform: $PLATFORM"
echo "  jobs:     $JOBS"
echo "  gram_api: $ROOT"
echo "  tglib:    $TGLIB_DIR"
echo "  toml:     $TOML"
echo "  out:      $OUT_DIR"

DOCKER_BUILDKIT=1 docker buildx build \
  --platform "$PLATFORM" \
  --provenance=false \
  --build-arg "JOBS=$JOBS" \
  --build-context "gram_api=$ROOT" \
  --build-context "tglib=$TGLIB_DIR" \
  --secret "id=telegram_toml,src=$TOML" \
  --target export \
  -f "$DOCKER_DIR/Dockerfile" \
  -o "type=local,dest=$OUT_DIR" \
  "$DOCKER_DIR"

# Promote tarball to dist/
shopt -s nullglob
tarballs=("$OUT_DIR"/gram-*-linux-"$ARCH".tar.gz)
if ((${#tarballs[@]} == 0)); then
  echo "no tarball produced under $OUT_DIR" >&2
  ls -la "$OUT_DIR" >&2 || true
  exit 1
fi
for t in "${tarballs[@]}"; do
  cp -f "$t" "$DIST/"
  echo "wrote $DIST/$(basename "$t")"
done
