# gram-http

Standalone HTTP server for **gram_api**: the same local UI as `gram start ui`, plus OpenAPI docs and a Swagger sandbox for trying bot/account requests.

Credentials from `telegram.toml` are **baked into the binary at compile time**. Runtime does not read that file.

## telegram.toml (build input)

Place at the repo root (or pass `GRAM_TELEGRAM_TOML`):

```toml
[telegram]
api_id = 123456
api_hash = "your_api_hash"
time_live = 2592000  # seconds (30 days)
```

- `api_id` / `api_hash` — Telegram application credentials (encoded, not stored as plaintext in the binary).
- `time_live` — how long after **build** the binary may run. At start (and every 6 hours) the process fetches current time over **HTTPS** ([timeanddate.com Helsinki](https://www.timeanddate.com/worldclock/finland/helsinki) `Date` header, fallback timeapi.io) and exits if `now > build_epoch + time_live`.

**Do not commit `telegram.toml`.** It contains secrets.

## Build and run

From the repo root:

```bash
make -f Makefile.build build
make -f Makefile.build start     # background, pid/log under build_http_tg/
make -f Makefile.build status
make -f Makefile.build stop
```

```bash
GRAM_TELEGRAM_TOML=./telegram.toml cargo build -p gram-http --release
./target/release/gram-http --host 127.0.0.1 --port 8788
```

Flags / env:

| Flag | Env | Default |
|------|-----|---------|
| `--host` | `GRAM_UI_HOST` | `127.0.0.1` |
| `--port` | `GRAM_UI_PORT` | `8788` |
| `--data` | `GRAM_DATA_DIR` | `~/.gram` |

Binding `0.0.0.0` exposes the UI on all interfaces — only do that on a trusted network.

## URLs

| Path | |
|------|--|
| http://127.0.0.1:8788/ | Web UI |
| http://127.0.0.1:8788/docs | OpenAPI (Swagger UI) |
| http://127.0.0.1:8788/sandbox | Alias of `/docs` (Try it out) |
| http://127.0.0.1:8788/openapi.json | Spec |
| http://127.0.0.1:8788/api/status | Health / summary |

This binary is always built with **accounts** (TDLib).

## Logging

Logs go to stderr (and to `build_http_tg/gram-http.log` when started via Makefile).

```bash
RUST_LOG=gram_http=debug,tower_http=info,tglib_tdlib=info ./target/release/gram-http
```

Default (Makefile / unset `RUST_LOG`): `gram_http=info,tower_http=info,tglib=info,tglib_tdlib=info`.

## Lifetime check

Fail-closed: if HTTPS time cannot be fetched, the process **does not start** (local clock cannot bypass expiry).

Dev-only override (documented, not for production):

```bash
GRAM_SKIP_TIME_CHECK=1 ./target/release/gram-http
```

This is deterrence, not DRM. Rebuild with a new `telegram.toml` / `time_live` after expiry.

## macOS DMG (CLI installer)

The same Makefile also builds a **Gram CLI** installer (not `gram-http`): `gram` with `--features accounts,embedded-telegram`, TDLib/OpenSSL dylibs vendored next to the binary, `.pkg` inside a `.dmg`. After install, `gram` is on PATH.

`api_id` / `api_hash` from `telegram.toml` are XOR-obfuscated into `gram` at compile time and remain usable for `time_live` seconds after the build epoch (same HTTPS fail-closed check as gram-http). After expiry the CLI exits and the keys are not applied.

```bash
make -f Makefile.build bundle-macos-arm64    # Apple Silicon
make -f Makefile.build bundle-macos-amd64    # Intel; needs x86_64 TDLib
make -f Makefile.build bundle-macos          # both
```

Artifacts: `dist/gram-<version>-macos-arm64.dmg` and `dist/gram-<version>-macos-amd64.dmg`.

## Linux Docker bundles (amd64 / arm64)

macOS Intel DMG needs an Intel Mac (Homebrew no longer installs x86_64 on Apple Silicon).
For **Linux amd64/arm64** portable tarballs (TDLib + OpenSSL vendored, keys baked in):

```bash
# sibling ../tglib required; telegram.toml at repo root
make -f Makefile.build bundle-docker-amd64
# → dist/gram-<version>-linux-amd64.tar.gz

make -f Makefile.build bundle-docker-arm64
# → dist/gram-<version>-linux-arm64.tar.gz
```

Extract and run:

```bash
tar -xzf dist/gram-*-linux-amd64.tar.gz
./bin/gram version
```

First build compiles TDLib inside Docker and can take a long time (especially `linux/amd64` under qemu on Apple Silicon).

Tips for `bundle-docker-amd64` on Apple Silicon:
- Give Docker Desktop ≥8 GB RAM (build uses `JOBS=1` to avoid OOM).
- Expect 1–3 hours for the first TDLib compile under qemu; later rebuilds are cached.
- Native `bundle-docker-arm64` is much faster on M-series Macs.

The installed CLI:

```bash
gram start ui --background    # pid/log under ~/.gram
gram stop ui
```
