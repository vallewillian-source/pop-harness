# desktop-tauri

Tauri 2 desktop shell for the Console, built in parallel with the Electron shell in `desktop/`. It
loads the server's own Console in a WebKitGTK webview and reuses the four local pages from the
Electron renderer unchanged. The product name, binary, identifier and desktop entry carry the
" (Tauri)" variant suffixes, so the two shells install side by side with separate data folders and
no shared state. Scope: Linux x64 on the target host (Fedora 44, GNOME 50.6 on Wayland, WebKitGTK
2.54.3, Tauri 2.13.1, Rust 1.100.0); macOS, Windows and release packaging are out of scope for this
phase.

The complete guide — architecture, Electron-to-Tauri parity matrix, security model and accepted
gaps, data folders, build and install, smoke contract, troubleshooting and platform findings — is
[`docs/guides/desktop-tauri.md`](../docs/guides/desktop-tauri.md).

## Layout

- `core/` — Rust library crate (`poph-desktop-tauri-core`) with the pure shell logic (product
  profile, variant, settings, URL/probe, shell state machine, guards, geometry, notifications
  rules, background/autostart and the local server: paths, secrets, logs, provisioner, supervisor,
  controller). It does not link GTK; CI builds and tests this crate.
- `app/` — Rust binary crate (`poph-desktop-tauri-app`) with the Tauri application, the
  `pop-harness-tauri` binary, IPC commands, capabilities, menu, tray, notifications, downloads,
  single instance, window state and background mode. It needs the GTK/WebKitGTK development
  packages and is built locally.
- `web/` — TypeScript package with the `window.desktop` and `window.consoleHost` bridge shims,
  typed against `desktop/src/shared/bridge.ts`. `web/scripts/build.mjs` bundles `src/init.ts` into
  the committed `app/gen/bridge-init.js`; the committed bundle carries no server origin, which the
  shell prefixes per navigation.
- `variant.json` — the name, executable, identifier and data-directory suffixes applied at build
  time and at startup.
- `scripts/` — `build.sh` (AppImage or unpacked build, variant naming, verification),
  `fix-appimage.sh` (bundled Wayland/xcb library check and removal), `tauri-config.mjs` (generated
  Tauri configuration and desktop template), `test.sh` and `typecheck.sh`; the smoke entry point
  `scripts/smoke.sh` is added by the smoke-suite change.
- `app/tauri.conf.json` and `app/capabilities/local.json` — CSP and the static local capability for
  the 20 `desktop_*` commands.

The folder is its own Cargo workspace with its own `Cargo.lock`, excluded from the root workspace.
`desktop-tauri/package.json` pins the Tauri CLI 2.13.1, esbuild, TypeScript and Vitest; `web/` is a
pnpm workspace package.

## Commands

```bash
bash desktop-tauri/scripts/test.sh        # core tests and web bridge tests
bash desktop-tauri/scripts/typecheck.sh   # web type check and committed bridge bundle check
```

The app crate and packaging need the system packages from `docs/guides/desktop-tauri.md`
(`webkit2gtk4.1-devel`, `gtk3-devel`, `libsoup3-devel`, and the rest). Build one product profile:

```bash
bash desktop-tauri/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir with poph and poph-extractor> --output <fresh dir>
bash desktop-tauri/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir> --dir --output <fresh dir>
```

`--server-bin` is required for profiles with `server.local = true` and refused otherwise. The
script builds the Electron renderer pages unchanged, regenerates the bridge bundle, generates the
Tauri configuration, runs `tauri build` and verifies the embedded desktop entry and bundled server
binaries; it installs and publishes nothing. The AppImage output is
`<executable>-tauri-<version>-x86_64.AppImage`; the `--dir` output is the unpacked binary plus its
`resources/` folder. See the guide for the full flag list, the GStreamer environment and the
AppImage fixes.

## Tests and CI

CI runs only the core crate tests, the web bridge tests and the bridge bundle check, with no GTK
packages. On a host with the GTK packages installed, also run the app crate and formatting checks
from the guide's "Tests and CI" section.
