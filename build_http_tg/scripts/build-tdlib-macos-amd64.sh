#!/usr/bin/env bash
# Cross-build OpenSSL + TDLib (libtdjson) for macOS x86_64 on Apple Silicon.
# Output: deps/macos-amd64/{lib,include}
#
# Usage:
#   bash build_http_tg/scripts/build-tdlib-macos-amd64.sh
#   make -f Makefile.build tdlib-macos-amd64
#   make -f Makefile.build bundle-macos-amd64
set -euo pipefail

ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
DEPS="${DEPS_DIR:-$ROOT/deps/macos-amd64}"
SRC="${SRC_DIR:-$ROOT/deps/src}"
JOBS="${JOBS:-$(sysctl -n hw.ncpu 2>/dev/null || echo 4)}"
OPENSSL_VER="${OPENSSL_VER:-3.5.2}"
# Match Homebrew HEAD tdlib when possible; override with TD_REF=v1.8.0 etc.
TD_REF="${TD_REF:-master}"

if [[ "$(uname -s)" != "Darwin" ]]; then
  echo "This script only runs on macOS" >&2
  exit 1
fi
if [[ "$(uname -m)" != "arm64" ]]; then
  echo "Expected Apple Silicon host (got $(uname -m))" >&2
  exit 1
fi

need() { command -v "$1" >/dev/null || { echo "missing: $1" >&2; exit 1; }; }
need cmake
need gperf
need curl
need tar
need git
need lipo

if [[ -f "$DEPS/lib/libtdjson.dylib" ]]; then
  archs="$(lipo -archs "$DEPS/lib/libtdjson.dylib" 2>/dev/null || true)"
  if [[ " $archs " == *" x86_64 "* ]]; then
    echo "already have x86_64 libtdjson at $DEPS/lib"
    exit 0
  fi
fi

mkdir -p "$SRC" "$DEPS"
PREFIX="$DEPS"
OPENSSL_PREFIX="$DEPS"
OPENSSL_TGZ="$SRC/openssl-$OPENSSL_VER.tar.gz"
OPENSSL_SRC="$SRC/openssl-$OPENSSL_VER"
TD_SRC="$SRC/td"

echo "==> OpenSSL $OPENSSL_VER (darwin64-x86_64)"
if [[ ! -f "$PREFIX/lib/libssl.dylib" ]] || ! lipo -archs "$PREFIX/lib/libssl.dylib" 2>/dev/null | grep -q x86_64; then
  if [[ ! -d "$OPENSSL_SRC" ]]; then
    curl -fsSL "https://github.com/openssl/openssl/releases/download/openssl-$OPENSSL_VER/openssl-$OPENSSL_VER.tar.gz" \
      -o "$OPENSSL_TGZ"
    tar -xzf "$OPENSSL_TGZ" -C "$SRC"
  fi
  rm -rf "$SRC/openssl-build-x86_64"
  mkdir -p "$SRC/openssl-build-x86_64"
  (
    cd "$OPENSSL_SRC"
    # Clean previous configure if any
    make distclean >/dev/null 2>&1 || true
    ./Configure darwin64-x86_64-cc \
      --prefix="$OPENSSL_PREFIX" \
      --openssldir="$OPENSSL_PREFIX/ssl" \
      shared no-tests no-docs
    make -j"$JOBS"
    make install_sw
  )
  lipo -archs "$PREFIX/lib/libssl.dylib" | grep -q x86_64
  echo "    openssl ok: $(lipo -archs "$PREFIX/lib/libssl.dylib")"
else
  echo "    openssl already present"
fi

echo "==> TDLib ($TD_REF) x86_64"
if [[ ! -d "$TD_SRC/.git" ]]; then
  git clone --depth 1 --branch "$TD_REF" https://github.com/tdlib/td.git "$TD_SRC" \
    || git clone --depth 1 https://github.com/tdlib/td.git "$TD_SRC"
fi
if [[ "$TD_REF" != "master" ]]; then
  git -C "$TD_SRC" fetch --depth 1 origin "$TD_REF" && git -C "$TD_SRC" checkout "$TD_REF" || true
fi

# 1) Native pass: generate sources (tl-parser must run as host arm64)
NATIVE_BUILD="$SRC/td-build-native"
rm -rf "$NATIVE_BUILD"
cmake -S "$TD_SRC" -B "$NATIVE_BUILD" \
  -DCMAKE_BUILD_TYPE=Release \
  -DTD_GENERATE_SOURCE_FILES=ON \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5
cmake --build "$NATIVE_BUILD" --target prepare_cross_compiling -j"$JOBS"

# 2) Cross-compile for Intel
XBUILD="$SRC/td-build-x86_64"
rm -rf "$XBUILD"
cmake -S "$TD_SRC" -B "$XBUILD" \
  -DCMAKE_SYSTEM_NAME=Darwin \
  -DCMAKE_OSX_ARCHITECTURES=x86_64 \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX="$PREFIX" \
  -DCMAKE_POLICY_VERSION_MINIMUM=3.5 \
  -DOPENSSL_ROOT_DIR="$OPENSSL_PREFIX" \
  -DOPENSSL_INCLUDE_DIR="$OPENSSL_PREFIX/include" \
  -DOPENSSL_CRYPTO_LIBRARY="$OPENSSL_PREFIX/lib/libcrypto.dylib" \
  -DOPENSSL_SSL_LIBRARY="$OPENSSL_PREFIX/lib/libssl.dylib" \
  -DOPENSSL_LIBRARIES="$OPENSSL_PREFIX/lib/libssl.dylib;$OPENSSL_PREFIX/lib/libcrypto.dylib" \
  -DCMAKE_IGNORE_PATH="/opt/homebrew;/opt/homebrew/include;/opt/homebrew/lib" \
  -DCMAKE_PREFIX_PATH="$OPENSSL_PREFIX"

cmake --build "$XBUILD" --target tdjson -j"$JOBS"

# Full `cmake --install` expects tdjson_static; copy the shared lib only.
mkdir -p "$PREFIX/lib" "$PREFIX/include"
shopt -s nullglob
for f in "$XBUILD"/libtdjson*.dylib; do
  cp -a "$f" "$PREFIX/lib/"
done
shopt -u nullglob
if [[ -e "$PREFIX/lib/libtdjson.1.8.67.dylib" && ! -e "$PREFIX/lib/libtdjson.dylib" ]]; then
  ln -sfn libtdjson.1.8.67.dylib "$PREFIX/lib/libtdjson.dylib"
fi
# Headers (best-effort)
if [[ -d "$TD_SRC/td/telegram" ]]; then
  mkdir -p "$PREFIX/include/td/telegram"
  cp -a "$TD_SRC/td/telegram/td_json_client.h" "$PREFIX/include/td/telegram/" 2>/dev/null || true
fi

archs="$(lipo -archs "$PREFIX/lib/libtdjson.dylib")"
if [[ " $archs " != *" x86_64 "* ]]; then
  echo "libtdjson is not x86_64 (got: $archs)" >&2
  exit 1
fi

echo "wrote $PREFIX"
echo "  libtdjson: $PREFIX/lib/libtdjson.dylib ($archs)"
echo "  openssl:   $PREFIX/lib/libssl.dylib"
echo
echo "Next:"
echo "  make -f Makefile.build bundle-macos-amd64"
