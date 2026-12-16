#!/usr/bin/env bash
# Stage gram + vendored TDLib/OpenSSL dylibs, then emit a macOS .pkg inside a .dmg.
set -euo pipefail

: "${ARCH:?ARCH is required (arm64|amd64)}"
: "${BIN:?BIN is required (path to gram)}"
: "${VERSION:?VERSION is required}"
: "${ROOT:?ROOT is required}"
: "${DIST:?DIST is required}"
: "${TDLIB_LIB_DIR:?TDLIB_LIB_DIR is required}"

case "$ARCH" in
  arm64) expected_arch=arm64 ;;
  amd64) expected_arch=x86_64 ;;
  *)
    echo "ARCH must be arm64 or amd64 (got: $ARCH)" >&2
    exit 1
    ;;
esac

if [[ ! -x "$BIN" ]]; then
  echo "gram binary not found or not executable: $BIN" >&2
  exit 1
fi

tdjson=""
for cand in "$TDLIB_LIB_DIR/libtdjson.dylib" "$TDLIB_LIB_DIR/libtdjson.1.8.0.dylib"; do
  if [[ -e "$cand" ]]; then
    tdjson="$cand"
    break
  fi
done
if [[ -z "$tdjson" ]]; then
  echo "libtdjson.dylib not found in TDLIB_LIB_DIR=$TDLIB_LIB_DIR" >&2
  exit 1
fi

check_arch() {
  local path="$1"
  local arches
  arches="$(lipo -archs "$path" 2>/dev/null || true)"
  if [[ -z "$arches" ]]; then
    echo "could not read architecture of $path" >&2
    exit 1
  fi
  if [[ " $arches " != *" $expected_arch "* ]]; then
    echo "$path is [$arches], expected $expected_arch for ARCH=$ARCH" >&2
    exit 1
  fi
}

check_arch "$BIN"
check_arch "$tdjson"

STAGE="$DIST/macos-$ARCH"
PAYLOAD="$STAGE/payload"
PREFIX="$PAYLOAD/usr/local/gram"
BINDIR="$PREFIX/bin"
LIBDIR="$PREFIX/lib"
SHARE="$PREFIX/share"
DMGROOT="$STAGE/dmg"
PKG_ID="com.igronet0.gram"
PKG_VERSION="$VERSION"
COMPONENT_PKG="$STAGE/gram-payload.pkg"
PRODUCT_PKG="$DMGROOT/Gram.pkg"
DMG="$DIST/gram-$VERSION-macos-$ARCH.dmg"

rm -rf "$STAGE"
mkdir -p "$BINDIR" "$LIBDIR" "$SHARE" "$PAYLOAD/usr/local/bin" "$DMGROOT"

cp "$BIN" "$BINDIR/gram"
chmod 755 "$BINDIR/gram"
ln -s ../gram/bin/gram "$PAYLOAD/usr/local/bin/gram"

is_system_dep() {
  case "$1" in
    /usr/lib/*|/System/*|@*) return 0 ;;
    *) return 1 ;;
  esac
}

copy_lib() {
  local src="$1"
  local dest_name real real_base
  dest_name="$(basename "$src")"
  if [[ -L "$src" ]]; then
    real="$(python3 -c 'import os,sys; print(os.path.realpath(sys.argv[1]))' "$src")"
    real_base="$(basename "$real")"
    if [[ ! -f "$LIBDIR/$real_base" ]]; then
      cp "$real" "$LIBDIR/$real_base"
      chmod 755 "$LIBDIR/$real_base"
    fi
    if [[ "$dest_name" != "$real_base" ]]; then
      ln -sfn "$real_base" "$LIBDIR/$dest_name"
    fi
  else
    if [[ ! -f "$LIBDIR/$dest_name" ]]; then
      cp "$src" "$LIBDIR/$dest_name"
      chmod 755 "$LIBDIR/$dest_name"
    fi
  fi
}

vendor_from() {
  local file="$1"
  local dep src dest
  while read -r dep; do
    [[ -z "$dep" ]] && continue
    is_system_dep "$dep" && continue
    src="$dep"
    if [[ ! -f "$src" ]]; then
      echo "missing linked library $dep (from $file)" >&2
      exit 1
    fi
    dest="$LIBDIR/$(basename "$src")"
    if [[ -e "$dest" ]]; then
      continue
    fi
    copy_lib "$src"
    dest="$LIBDIR/$(basename "$(python3 -c 'import os,sys; print(os.path.realpath(sys.argv[1]))' "$src")")"
    vendor_from "$dest"
  done < <(otool -L "$file" | awk 'NR>1 {print $1}')
}

copy_lib "$tdjson"
vendor_from "$BINDIR/gram"
# Follow libs we just copied (tdjson → openssl).
for lib in "$LIBDIR"/*.dylib; do
  [[ -f "$lib" && ! -L "$lib" ]] || continue
  vendor_from "$lib"
done

rewrite_deps() {
  local file="$1"
  local base dep depbase
  base="$(basename "$file")"
  if [[ "$file" == *"/bin/"* ]]; then
    install_name_tool -add_rpath "@loader_path/../lib" "$file" 2>/dev/null || true
  else
    install_name_tool -id "@rpath/$base" "$file"
  fi
  while read -r dep; do
    [[ -z "$dep" ]] && continue
    is_system_dep "$dep" && continue
    depbase="$(basename "$dep")"
    if [[ "$file" == *"/bin/"* ]]; then
      install_name_tool -change "$dep" "@rpath/$depbase" "$file"
    elif [[ "$depbase" != "$base" ]]; then
      install_name_tool -change "$dep" "@loader_path/$depbase" "$file"
    fi
  done < <(otool -L "$file" | awk 'NR>1 {print $1}')
}

rewrite_deps "$BINDIR/gram"
for lib in "$LIBDIR"/*.dylib; do
  [[ -f "$lib" && ! -L "$lib" ]] || continue
  rewrite_deps "$lib"
done

if command -v codesign >/dev/null 2>&1; then
  codesign --force -s - "$BINDIR/gram" >/dev/null
  for lib in "$LIBDIR"/*.dylib; do
    [[ -f "$lib" && ! -L "$lib" ]] || continue
    codesign --force -s - "$lib" >/dev/null
  done
fi

assert_no_brew_paths() {
  local file="$1"
  local leftover
  leftover="$(otool -L "$file" | awk 'NR>1 {print $1}' | grep -E '^/(opt/homebrew|usr/local)/' || true)"
  if [[ -n "$leftover" ]]; then
    echo "unbundled Homebrew paths remain in $file:" >&2
    echo "$leftover" >&2
    exit 1
  fi
}

assert_no_brew_paths "$BINDIR/gram"
for lib in "$LIBDIR"/*.dylib; do
  [[ -f "$lib" && ! -L "$lib" ]] || continue
  assert_no_brew_paths "$lib"
done

cat >"$SHARE/README.txt" <<EOF
Gram CLI ${VERSION} (${ARCH})

Installed to:
  /usr/local/gram/bin/gram
  /usr/local/bin/gram          (symlink, on PATH)

TDLib (libtdjson) and OpenSSL are bundled next to the binary.
No Homebrew tdlib is required on the client Mac.

Commands:
  gram version
  gram status
  gram start ui                 # foreground
  gram start ui --background    # background (pid/log under ~/.gram)
  gram stop ui
  gram bot …
  gram acc …                    # TDLib user accounts

Data directory: ~/.gram  (override with --data or GRAM_DATA_DIR)

Telegram api_id / api_hash are baked into this binary (XOR) from telegram.toml at
build time. They work for time_live seconds after the build; then gram exits and
the keys are no longer available.
EOF

cp "$SHARE/README.txt" "$DMGROOT/README.txt"

pkgbuild \
  --root "$PAYLOAD" \
  --identifier "$PKG_ID" \
  --version "$PKG_VERSION" \
  --install-location / \
  "$COMPONENT_PKG"

productbuild \
  --package "$COMPONENT_PKG" \
  "$PRODUCT_PKG"

mkdir -p "$DIST"
rm -f "$DMG"
hdiutil create \
  -volname "Gram ${VERSION} (${ARCH})" \
  -srcfolder "$DMGROOT" \
  -ov \
  -format UDZO \
  "$DMG" >/dev/null

echo "wrote $DMG"
echo "  pkg  $PRODUCT_PKG"
echo "  bin  $BINDIR/gram"
echo "  libs $LIBDIR"
