#!/bin/sh
# Assemble portable Linux gram tarball (runs inside Docker bundle stage).
set -eu

mkdir -p /out out/bin out/lib out/share
cp bin/gram out/bin/gram
cp -a lib-td/libtdjson.so* out/lib/

SSL_REAL="$(ls /usr/lib/*/libssl.so.3 /lib/*/libssl.so.3 2>/dev/null | head -1 || true)"
CRYPTO_REAL="$(ls /usr/lib/*/libcrypto.so.3 /lib/*/libcrypto.so.3 2>/dev/null | head -1 || true)"
if [ -z "$SSL_REAL" ] || [ -z "$CRYPTO_REAL" ]; then
  echo "libssl.so.3 / libcrypto.so.3 not found" >&2
  exit 1
fi
cp -a "$SSL_REAL" out/lib/libssl.so.3
cp -a "$CRYPTO_REAL" out/lib/libcrypto.so.3

patchelf --set-rpath '$ORIGIN/../lib' out/bin/gram
for so in out/lib/*.so*; do
  if [ -f "$so" ] && [ ! -L "$so" ]; then
    patchelf --set-rpath '$ORIGIN' "$so" || true
  fi
done

VERSION="$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml | head -1)"
ARCH="$(uname -m)"
case "$ARCH" in
  x86_64) ARCH_TAG=amd64 ;;
  aarch64|arm64) ARCH_TAG=arm64 ;;
  *) ARCH_TAG="$ARCH" ;;
esac

cat >out/share/README.txt <<EOF
Gram CLI ${VERSION} (linux-${ARCH_TAG})

Layout:
  bin/gram
  lib/libtdjson.so*  libssl.so.3  libcrypto.so.3

Run:
  ./bin/gram version
  ./bin/gram start ui --background
  ./bin/gram stop ui

api_id/api_hash are baked in (XOR) with time_live from telegram.toml.
EOF

tar -C out -czf "/out/gram-${VERSION}-linux-${ARCH_TAG}.tar.gz" .
cp -a out /out/payload
ls -la /out
