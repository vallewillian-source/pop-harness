# desktop-tauri

Tauri 2 desktop shell for the Console, built in parallel with the Electron
shell in `desktop/`. The name carries the " (Tauri)" suffix so the two
variants stay distinct in the desktop menu.

## Layout

- `core/` — Rust library crate (`poph-desktop-tauri-core`) with the shell
  logic that does not link GTK. This is the crate CI builds and tests.
- `app/` — Rust binary crate (`poph-desktop-tauri-app`) holding the Tauri
  application. It is a workspace member, but CI does not build it until the
  GTK/WebKit system packages are present; the placeholder `main` is filled
  by a later task.
- `web/` — TypeScript package with the bridge shim injected into pages.
- `variant.json` — name, executable, identifier and data directory suffixes
  that mark this variant.
- `scripts/` — `test.sh` and `typecheck.sh` entry points.

The folder is its own Cargo workspace with its own `Cargo.lock`, and the
root workspace excludes it. The root `package.json` pins the Tauri CLI,
TypeScript, Vitest and esbuild; `web/` is a pnpm workspace package.

## Bridge init script

`web/scripts/build.mjs` bundles `web/src/init.ts` with esbuild into the
committed `app/gen/bridge-init.js`. The shell prefixes that bundle with the
configured server origin as a JSON literal on `window.__POPH_SERVER_ORIGIN__`
when it builds the per-navigation init script, so the committed bundle itself
carries no origin. On the `tauri://localhost` app origin the script defines
only `window.desktop`; on the configured server origin it defines only the
frozen `window.consoleHost` v2; on any other origin it defines nothing.
`bash desktop-tauri/scripts/typecheck.sh` regenerates the bundle in memory
and fails when the committed file is out of date.

## Test

```bash
bash desktop-tauri/scripts/test.sh
bash desktop-tauri/scripts/typecheck.sh
```
