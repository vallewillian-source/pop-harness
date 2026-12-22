# POP Harness Desktop

Tauri 2 desktop app for the POP Harness Console, built from product profiles. One shell produces the
Linux x64 AppImage, the macOS arm64 `.app`/`.dmg`/`.zip` and the Windows x64 NSIS setup. Full
documentation is in the [desktop app guide](../docs/guides/desktop-app.md) and the
[desktop install guide](../docs/getting-started/desktop.md).

## Layout

- `core/` — Rust library crate `poph-desktop-tauri-core`: pure shell logic (product profile,
  settings, URL normalization, probe, shell state machine, navigation and permission guards, locale,
  geometry, notifications rules, background/autostart) and the local server (`local/`: paths,
  binaries, child environment, `poph.toml`, port policy, secrets, logs, provisioner, supervisor,
  controller, LLM connection test). No GTK or Tauri dependency.
- `app/` — Rust binary crate `poph-desktop-tauri-app` producing the `pop-harness` binary: Tauri
  webview window, IPC commands, runtime capabilities, menu, tray, notifications backend, downloads,
  single instance, window state, title sync, background and quit handling. It embeds the committed
  bridge bundle `app/gen/bridge-init.js`.
- `web/` — pnpm workspace package `@vallewillian-source/pop-harness-desktop-tauri-web`: TypeScript
  bridge shims for `window.desktop` and `window.consoleHost` (version 2) typed against
  `src/shared/bridge.ts`, built by `web/scripts/build.mjs` into `app/gen/bridge-init.js`.
- `src/` — the reused renderer sources (`src/renderer/` for the four local pages: connect, offline,
  setup and local server), shared bridge types (`src/shared/`) and translation catalogues
  (`src/i18n/en-US`, `src/i18n/pt-BR`).
- `products/` — product profiles. `products/pop-harness/` is the POP Harness app in `prompt` mode
  with `server.local: true`; `products/test-fixed/` is a fixed-mode profile used by the smoke suite.
  Each profile has `product.json` and `icons/`; identity (product name, executable, identifier and
  desktop entry) comes straight from `product.json` at build time and at startup.
- `scripts/` — build, configuration generation, AppImage installer and fix script, and tests.
- `smoke/` — the local WebDriver smoke suite (specs TSK-01 through TSK-19).

The folder is its own Cargo workspace with its own `Cargo.lock`, excluded from the root workspace.
The root `package.json` pins the Tauri CLI 2.13.1, Vite, TypeScript, Vitest and esbuild.

## Commands

```bash
pnpm --dir desktop install
pnpm --dir desktop typecheck
pnpm --dir desktop test
pnpm --dir desktop icons
bash desktop/scripts/typecheck.sh
bash desktop/scripts/test.sh
node desktop/scripts/product-check.mjs desktop/products/pop-harness
```

`bash desktop/scripts/test.sh` runs the Node script tests (`node --test scripts/tests/*.test.mjs`),
the renderer Vitest suite, the core cargo tests and the web Vitest suite. `bash
desktop/scripts/typecheck.sh` runs both TypeScript projects and checks the bridge bundle freshness.

For the `pop-harness` profile (`server.local: true`), unpacked and source runs resolve `poph` from
`POPH_BINARY` or `POPH_SERVER_BIN_DIR`; `poph-extractor` is taken from the same directory when
present (`POPH_EXTRACTOR_BINARY` overrides it). Packaged builds use the bundled
`resources/server/poph` and `resources/server/poph-extractor` (`.exe` on Windows). Overrides for
tests and side-by-side runs:

```bash
pop-harness --pop-product desktop/products/pop-harness \
  --pop-user-data /tmp/pop-user --pop-server-data /tmp/pop-server
```

Build the renderer pages into `desktop/app/ui` and run from source:

```bash
pnpm --dir desktop exec vite build --config desktop/vite.renderer.config.ts --outDir desktop/app/ui
cargo build --manifest-path desktop/Cargo.toml -p poph-desktop-tauri-app --locked
desktop/target/debug/pop-harness --pop-product desktop/products/pop-harness \
  --pop-user-data <temp dir> --pop-server-data <temp dir>
```

## Packaging

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir with poph and poph-extractor> --output <fresh dir>
bash desktop/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir> --dir --output <fresh dir>
bash desktop/scripts/smoke.sh --poph <poph-binary> [--server-bin <dir>] [--app <unpacked dir>] [--out <dir>]
```

`build.sh` detects the host and refuses to cross-build; the version comes from `desktop/package.json`.
The `pop-harness` profile has `server.local = true`, so `--server-bin <dir>` is required: a directory
holding `poph` and `poph-extractor` for the host platform (with `.exe` on Windows). The flag is
refused for profiles without `server.local = true`. `server-bin-check.mjs` verifies each binary
against the host platform and both are bundled under `server/` resources with the executable bit on
POSIX. Outputs per host:

- Linux: `pop-harness-<version>-x86_64.AppImage` (or unpacked `pop-harness` plus `resources/` with
  `--dir`). `fix-appimage.sh` reports bundled Wayland/xcb libraries; `--fix-bundled-libs` removes
  them and needs `appimagetool`. Use `desktop/scripts/install-appimage.sh <AppImage>` to install into
  the app grid for the current user (`--uninstall` removes the installed files).
- macOS: `POP Harness.app`, `pop-harness-<version>-macos-arm64.dmg` and
  `pop-harness-<version>-macos-arm64.zip` (arm64, ad-hoc signed via `app/Info.plist`).
- Windows: `pop-harness-<version>-x64-setup.exe` (NSIS per-user install with the WebView2
  bootstrapper).

`smoke.sh` runs the local smoke suite against a disposable token-mode `poph` server, fake LLM stub,
fake opener and fake notifier; outputs under `--out` include `results.json`, screenshots and logs.
It is local only and not part of CI.

## Workflows

`.github/workflows/ci.yml` runs the `Desktop` job (type check and unit tests) on Linux and the
`desktop-portability` job on `macos-15` and `windows-2022` (core clippy, core tests, the OS
integration proof and `cargo check` of the app) when `desktop/**` changes. The local PR gate is
`bash scripts/ci-fast.sh`.

`.github/workflows/desktop-release.yml` is manual (`workflow_dispatch` with a `version` input that
must equal `desktop/package.json`'s version). It builds the release `poph` and `poph-extractor`
binaries, runs `build.sh --server-bin` on `ubuntu-22.04`, `macos-15` and `windows-2022`, collects
`POP-Harness-Desktop-<version>-{linux-x86_64.AppImage,macos-arm64.dmg,macos-arm64.zip,windows-x64-setup.exe}`
with `SHA256SUMS` and `SIZES.txt` via `scripts/release/collect-desktop-artifacts.mjs`, and a final
`sign` job GPG-signs `SHA256SUMS` and each asset into
`POP-Harness-Desktop-<version>-signatures`. It publishes nothing; see Release signing in the
[desktop app guide](../docs/guides/desktop-app.md#release-signing).
