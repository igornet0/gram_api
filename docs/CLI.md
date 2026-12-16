# CLI (`gram`)

Control plane for `gram_api`. Thin layer over library Bot / Account APIs.

## Install

```bash
# Bot-only CLI + UI
cargo install --path . --bin gram

# Bot + user accounts (links TDLib / tdjson)
cargo install --path . --bin gram --features accounts
```

### macOS DMG (arm64 / amd64)

From the repo root, with TDLib available at build time (`brew install tdlib openssl@3`). The installer vendors `libtdjson` + OpenSSL so the client Mac does not need Homebrew TDLib.

```bash
make -f Makefile.build bundle-macos-arm64
# → dist/gram-<version>-macos-arm64.dmg

# Intel / amd64 macOS DMG from Apple Silicon (cross-builds OpenSSL + TDLib first):
make -f Makefile.build tdlib-macos-amd64   # once; writes deps/macos-amd64/
make -f Makefile.build bundle-macos-amd64
# → dist/gram-<version>-macos-amd64.dmg

# Linux amd64 (Docker):
make -f Makefile.build bundle-docker-amd64
# → dist/gram-<version>-linux-amd64.tar.gz
```

Note: Intel Homebrew is gone on Apple Silicon. `tdlib-macos-amd64` cross-compiles
`libtdjson` + OpenSSL for `x86_64-apple-darwin` under `deps/macos-amd64/` (~20–40 min).

Open the DMG and run `Gram.pkg`. That installs `/usr/local/gram/` and a `gram` symlink on PATH (`/usr/local/bin/gram`). Then:

```bash
gram version
gram start ui --background
gram stop ui
```

DMG builds enable `--features accounts,embedded-telegram`. `api_id` / `api_hash` from repo-root `telegram.toml` (or `GRAM_TELEGRAM_TOML` / `TOML=`) are XOR-obfuscated into the binary at compile time. They stay usable for `time_live` seconds after the build epoch (HTTPS time check, fail-closed). After that the process refuses to run and the keys are not applied.

## Layout

```
~/.gram/
├── config.toml
├── accounts/<phone>/     # only with --features accounts
├── bots/<name>/
│   ├── bot.toml
│   └── token             # mode 0600
├── logs/
└── ui/
```

Override root: `gram --data ./data …` or `GRAM_DATA_DIR`.

## Commands

```bash
gram version
gram status
gram bot list|add|remove|start|stop|status
gram bot me <name>
gram bot send <name> <chat> "hello"
gram bot get-chat <name> <chat_id>
gram bot call <name> <method> ['{"chat_id":1}']
gram start ui [--host 127.0.0.1] [--port 8788] [--background|-d]
gram stop ui
gram acc …   # requires --features accounts
```

`gram start ui --background` writes pid to `~/.gram/ui/ui.pid` and logs to `~/.gram/logs/ui.log`. `gram stop ui` stops that process.

`gram bot call` proxies any JSON Bot API method (`getMe`, `sendSticker`, `getUpdates`, …).

### Accounts (feature `accounts`)

macOS DMG / `--features embedded-telegram` injects baked-in credentials; `~/.gram/config.toml` is not required for `api_id` / `api_hash`.

```bash
# cargo/dev builds without embedded-telegram: set [telegram] in config.toml or TELEGRAM_API_* env
gram acc login +79854444444
gram acc list
gram acc status 79854444444
gram acc profile 79854444444
gram acc chats 79854444444
gram acc search 79854444444 channelname
gram acc send 79854444444 @channel "hello"
gram acc edit 79854444444 @channel 123 "updated"
gram acc delete 79854444444 @channel 123 124
gram acc forward 79854444444 @from @to 123
gram acc photo 79854444444 @channel ./pic.jpg --caption "hi"
gram acc document 79854444444 @channel ./file.pdf
gram acc join 79854444444 publicchannel
gram acc leave 79854444444 @channel
```

Auth code / 2FA are prompted interactively (or `GRAM_AUTH_CODE` / `GRAM_2FA_PASSWORD`). Never pass 2FA on argv.

## Architecture

CLI and Web UI share `gram_api::control` (`BotService`, `AccountService`).
HTTP ops: `POST /api/bots/:name/call` and `/api/accounts/:id/...` (see OpenAPI in gram-http).
