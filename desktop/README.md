# POP Harness Desktop

Electron shell for the POP Harness Console. One hardened app is built from product profiles: each profile supplies its name, app id, executable, icons and server mode (`prompt` or `fixed`), with an optional managed local server (`server.local`).

The Tauri 2 shell lives in this package: `core/` is the Rust library crate (`poph-desktop-tauri-core`) with the pure shell logic and the local server, `app/` is the Rust binary crate (`poph-desktop-tauri-app`, the `pop-harness-tauri` binary) with the Tauri application, `web/` is the TypeScript package with the `window.desktop` and `window.consoleHost` bridge shims (bundled by `web/scripts/build.mjs` into the committed `app/gen/bridge-init.js`), and `variant.json` carries the name, executable, identifier and data-directory suffixes applied at build time and at startup. Its architecture, parity matrix, security model and build steps are in the [Desktop shell on Tauri guide](../docs/guides/desktop-tauri.md). The folder is its own Cargo workspace with its own `Cargo.lock`, excluded from the root workspace; the root `package.json` pins the Tauri CLI 2.13.1, esbuild, TypeScript and Vitest, and `web/` is a pnpm workspace package.

## Commands

```bash
pnpm --dir desktop install
pnpm --dir desktop typecheck
pnpm --dir desktop test
pnpm --dir desktop build:app
pnpm --dir desktop dev -- --pop-product <product-dir>
```

For the `pop-harness` profile (`server.local = true`), unpacked/dev runs resolve `poph` from `POPH_BINARY` or `POPH_SERVER_BIN_DIR`; `poph-extractor` is taken from the same directory when present (`POPH_EXTRACTOR_BINARY` overrides it). Packaged builds use `resources/server/poph` and `resources/server/poph-extractor` (with `.exe` on Windows).

```bash
POPH_SERVER_BIN_DIR="$PWD/target/release" pnpm --dir desktop dev -- \
  --pop-product desktop/products/pop-harness --pop-user-data /tmp/pop-user --pop-server-data /tmp/pop-server
```

`--pop-user-data=<dir>` overrides the app data folder (`settings.json`) and `--pop-server-data=<dir>` overrides the local server folder for tests and side-by-side runs.

The type check and unit tests (including the local-server modules: paths, settings migration, secrets, provisioner, supervisor, background/start at login, IPC validation, shell modes and UI components) run with:

```bash
bash desktop/scripts/typecheck.sh
bash desktop/scripts/test.sh
```

`.github/workflows/ci.yml` runs the type check and the unit tests in the `Desktop` job; installs skip the Electron binary download (`ELECTRON_SKIP_BINARY_DOWNLOAD=1`).

## Packaging and smoke

Use a fresh output directory for each installer build (the AppImage verification selects files newer than the build start in that directory):

```bash
bash scripts/build.sh --product products/pop-harness --linux --server-bin <dir> --output /tmp/pop-harness-release
bash scripts/build.sh --product products/pop-harness --linux --dir --server-bin <dir> --output /tmp/pop-harness-unpacked
bash scripts/smoke.sh --poph <poph-binary> [--app <unpacked dir>] [--out <dir>]
```

### Bundled server binaries

The `pop-harness` profile has `server.local = true`, so its build requires `--server-bin <dir>`: a directory holding `poph` and `poph-extractor` (with `.exe` for Windows builds), built for the target platform. The flag is refused for profiles without `server.local = true`, such as `test-fixed`. The build verifies each binary against the target platform (ELF x86-64 for Linux, Mach-O arm64 for macOS, PE32+ x64 for Windows), prints its size and sha256, and bundles both files under `resources/server/` with the executable bit set.

Profiles with `server.local = true` build only narrowed targets: Linux x64 (AppImage, rpm, deb), macOS arm64 (dmg, zip) and Windows x64 (NSIS). On macOS, when `CSC_LINK` is not set, the app and its nested binaries are signed ad-hoc (`identity: "-"`; the bundled Rust binaries need no extra entitlement beyond `build/entitlements.mac.plist`).

### Release and server portability workflows

`.github/workflows/desktop-release.yml` (`workflow_dispatch` with the `version` input, which must equal `desktop/package.json`'s version) runs on native runners (`ubuntu-22.04`, `macos-15`, `windows-2022`): it bundles the Console, builds the release `poph` and `poph-extractor` binaries, runs `node scripts/server-smoke.mjs --extractor-check --skip-model`, typechecks, runs the desktop unit tests on Linux, builds with `build.sh --server-bin`, verifies the macOS ad-hoc signature and runs the Electron smoke under `xvfb-run` on Linux. It uploads `POP-Harness-Desktop-<version>-linux-x86_64.AppImage`, `…-macos-arm64.dmg`, `…-macos-arm64.zip` and `…-windows-x64-setup.exe` with `SHA256SUMS` (14-day retention) and publishes nothing. A final `sign` job on `ubuntu-22.04` GPG-signs a combined `SHA256SUMS` and each asset (detached `.asc` per file) and uploads `POP-Harness-Desktop-<version>-signatures`; see Release signing in [`docs/guides/desktop-app.md`](../docs/guides/desktop-app.md).

`.github/workflows/server-portability.yml` runs on dispatch, weekly, and pull requests touching `crates/poph-files/**`, `crates/poph/src/server.rs`, `scripts/server-smoke.mjs` or the workflow. It checks the model download on `ubuntu-22.04` and runs `scripts/server-smoke.mjs --extractor-check --skip-model` on `ubuntu-22.04`, `macos-15` and `windows-2022`, uploading `poph`, `poph-extractor`, `results.json` and `SHA256SUMS` per target (7-day retention). Neither workflow is part of the `CI result` gate.

### Smoke

`desktop/scripts/smoke.sh --poph <poph-binary> [--app <unpacked dir>] [--out <dir>]` runs the local Electron smoke suite with Playwright `_electron` against a disposable token-mode `poph` server. Without `--app` it builds the unpacked `pop-harness` app with `--dir --server-bin <dir of poph>`; the directory of `--poph` must also contain `poph-extractor`. Outputs under `--out` include `results.json`, Dark/Light screenshots, `fuses.txt`, `opener.log`, `notifier.log` and `poph/poph-<port>.log`.

Specs:

- **DSK-01..DSK-13** cover the remote-server shell: connect page, refusals, token login, relaunch, Change server, offline page, external links, isolation and sandbox, fixed mode, token session parity and native notifications.
- **DSK-14..DSK-19** cover the local-server flow and land with the Electron smoke task (their spec files are `desktop/smoke/specs/dsk-14-choice.spec.ts` through `dsk-19-upgrade.spec.ts`, with the fake LLM stub and process checks under `desktop/smoke/harness/**`; `smoke.sh` passes `--poph`/`--server-bin` through): DSK-14 clean profile shows the choice (Dark/Light); DSK-15 local setup with the fake OpenAI-compatible LLM stub and skip-model ends on the Console signed in, `/healthz` 200 and the stub reply in test chat; DSK-16 relaunch opens the Console signed in and Quit leaves no `poph` process and frees the port; DSK-17 switches local → remote through the Stop dialog and back to local without reinstall; DSK-18 forces a setup failure and recovers through Retry; DSK-19 opens a schema-1 `remote` settings file directly with no setup page.

The user guides are [`docs/getting-started/desktop.md`](../docs/getting-started/desktop.md) (install per OS, local setup, data folders, backup, switching servers, troubleshooting, uninstall) and [`docs/guides/desktop-app.md`](../docs/guides/desktop-app.md) (product profiles, server modes, local server, security model, builds per platform, workflows, the smoke suite and troubleshooting).
