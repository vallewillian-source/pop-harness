# POP Harness Desktop

Electron shell for the POP Harness Console. One hardened app is built from product profiles: each profile supplies its name, app id, executable, icons and server mode (`prompt` or `fixed`).

## Commands

```bash
pnpm --dir desktop install
pnpm --dir desktop typecheck
pnpm --dir desktop test
pnpm --dir desktop build:app
pnpm --dir desktop dev -- --pop-product <product-dir>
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

The `pop-harness` profile has `server.local = true`, so its build requires `--server-bin <dir>`: a directory holding `poph` and `poph-extractor` (with the `.exe` suffix for Windows builds), built for the target platform. The flag is refused for profiles without `server.local = true`, such as `test-fixed`. The build verifies each binary against the target platform (ELF x86-64 for Linux, Mach-O arm64 for macOS, PE32+ x64 for Windows), prints its size and sha256, and bundles both files under `resources/server/` with the executable bit set.

Profiles with `server.local = true` build only narrowed targets: Linux x64 (AppImage, deb, rpm), macOS arm64 (dmg, zip) and Windows x64 (NSIS). On macOS, when `CSC_LINK` is not set, the app and its nested binaries are signed ad-hoc (`identity: "-"`); the bundled Rust binaries need no extra entitlement beyond the ones in `build/entitlements.mac.plist`.

The user guide is [`docs/guides/desktop-app.md`](../docs/guides/desktop-app.md): product profiles, builds per platform, signing variables, security model, session behavior, the local smoke suite (DSK-01..DSK-12) and troubleshooting.
