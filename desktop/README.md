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

The user guide is `docs/guides/desktop-app.md` (added by EDC-05).
