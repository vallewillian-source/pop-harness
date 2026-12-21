# Desktop app (Electron)

The desktop app wraps the POP Harness Console in a hardened Electron window. One shell is built from
a **product profile**: the profile supplies the name, app id, executable, icons and the server mode
(`prompt` or `fixed`, optionally with a managed local server). The POP Harness profile lives in
`desktop/products/pop-harness/`; another product ships its own profile and icons in its own
repository and reuses this shell.

The parallel Tauri 2 shell, with its own parity matrix, security model and build steps, is in [Desktop shell on Tauri](desktop-tauri.md).

The shell does not re-implement the Console. It loads the server's own Console URL at the top level
of a hardened window, so login, cookies, SSE, modules and access rules are exactly those of the
server at that origin. Local pages served by the app itself (`app://local/connect.html`,
`app://local/offline.html`, `app://local/setup.html` and `app://local/local-server.html`) cover
choosing the server, the offline state, the first-run choice and setup wizard, and the Local server
page.

## Product profile

A profile is a directory with `product.json` and an `icons/` folder. Build and startup validate it
with the schema version 1 and refuse unknown keys.

| Field | Rule |
| --- | --- |
| `schema` | `1` |
| `id` | kebab-case (`[a-z0-9]+(-[a-z0-9]+)*`) |
| `appId` | reverse-DNS, e.g. `io.github.vallewillian-source.popharness` |
| `productName` | non-empty display name, also the `app.setName` value and desktop entry name |
| `executableName` | `[a-z0-9-]+`; binary name, `StartupWMClass` and `desktopName` (`<executableName>.desktop`) |
| `description` | package description and Linux synopsis |
| `linuxCategory` | freedesktop category (e.g. `Network`) |
| `server` | `{ "mode": "prompt" }`, `{ "mode": "prompt", "local": true }` or `{ "mode": "fixed", "url": "<http(s) origin>" }` |

`icons/` holds `icon.png` (1024×1024), `icon-512.png` (512×512), `icon.ico` (16–256 px),
`icon.icns` (16–1024 px) and optionally `icon.svg`. The optional boolean `server.local` is accepted
only with `mode: "prompt"`; a profile with `mode: "fixed"` and `local: true` is refused. Verify a
profile with:

```bash
node desktop/scripts/product-check.mjs desktop/products/pop-harness
```

Committed profiles:

- `desktop/products/pop-harness/` — the POP Harness app in `prompt` mode with `server.local: true`.
- `desktop/products/test-fixed/` — a generic `fixed`-mode profile with placeholder URL
  `http://127.0.0.1:1`. It is never released; the smoke copies it to a temporary directory and
  substitutes the disposable server URL.

## Server modes

- **prompt** — first launch without a saved server shows the connect page, or the choice page when
  the profile has `server.local: true` (see [Local server](#local-server)). The connect input
  accepts `host`, `host:port` or an `http(s)://` origin; a bare loopback/private host defaults to
  `http`, any other host to `https`. Paths, queries, fragments and credentials are refused, and
  plain `http` to a non-loopback host shows a warning. Saving probes `GET <origin>/healthz` (200) and
  `GET <origin>/admin/v1/ui-config` (JSON with a string `product_name`), each with a 5 s timeout,
  writes the origin to `settings.json` and loads the Console. The menu item **Server → Change
  server…** reopens the choice page when the profile has `server.local: true` and the connect page
  otherwise, with the saved value; **Cancel** returns to the Console. **Server → Local server…**
  exists only for `server.local: true` profiles.
- **fixed** — the origin comes only from the profile's `server.url`. There is no connect page, no
  choice page, no Local server page, no **Server** menu and no `server.local` mode; environment and
  flag overrides are not accepted.
- **offline** — a main-frame load failure (or a failed start probe) shows the offline page with the
  address, **Try again** and, in prompt mode, **Change server**. When `serverKind` is `local`, the
  offline page also offers **Local server…**, which opens the Local server page (and returns there
  on back). While the page is visible the app retries automatically every 10 s.

Settings live in `<userData>/settings.json`, written atomically with mode `0600` on POSIX.
`--pop-user-data=<dir>` sets `userData` before ready for tests and side-by-side runs; the schema is:

```json
{
  "schema": 2,
  "server": null,
  "serverKind": "local",
  "window": { "bounds": null, "maximized": false },
  "local": { "startAtLogin": false, "keepRunning": false }
}
```

`server` is a canonical remote origin or `null`; `serverKind` is `"remote"`, `"local"` or `null`;
`local` holds the two local-server preferences. A schema-1 file (`schema`, `server`, `window` only)
is migrated on load to schema 2 with `serverKind = server ? "remote" : null` and the local
preferences off, then rewritten atomically. Unknown keys, invalid values or an unreadable file
become empty settings. Choosing the local server stores `serverKind: "local"` and clears `server`;
saving a remote server stores `serverKind: "remote"` and its origin.

### Choice page

In a `prompt` profile with `server.local: true`, the setup page (`setup.html`) first shows a choice
between **Use this computer as the server** and **Connect to an existing server**:

- Choosing **Use this computer as the server** stores `serverKind: "local"`. If the local server is
  already configured it starts and opens the Console with no wizard; otherwise the setup wizard runs.
  When the app is offline on the local server, choosing it opens the Local server page instead.
- Choosing **Connect to an existing server** stops any active local server, clears the local kind
  and opens the connect page (prefilled when a saved remote server exists). The connect page has a
  **Back to choice** link for `server.local` profiles.
- An existing installation with a saved remote server keeps opening it after upgrade; the choice
  page is reached from **Server → Change server…**.

## Local server

A profile with `server.mode = "prompt"` and `server.local = true` lets the app install, configure,
start and supervise a POP Harness server on the same computer. The flow ends on the Console signed
in, with no terminal. `desktop/products/pop-harness` opts in; fixed profiles do not change.

### Setup wizard

The wizard (`setup.html`, reachable while `serverKind` is `local` and the local server is not yet
configured) runs four numbered steps and then the installation:

1. **System check** (automatic, `local-check`): creates the server folders, prepares `secrets.bin`,
   runs the bundled `poph --version` (and `poph doctor --json` when a configuration already exists),
   checks at least 1 GiB free in the server folder, checks the folder is writable and selects a free
   loopback port. A failing row shows its cause and **Try again** (or **Back** to the choice).
2. **Your organization**: organization name (default "My organization", required) and Console
   language (`en-US` or `pt-BR`, default from the OS locale).
3. **AI model**: OpenAI-compatible provider address, model name and API key, or **Configure later**.
   **Test connection** calls `GET {url_base}/models` with the optional bearer key, 5 s timeout, and
   no completion; it sends no paid request. Leaving address and model empty is accepted as
   "configure later". The API key is stored in `secrets.bin`, not in `poph.toml`.
4. **Knowledge search**: download the search model now (about 127 MB) or **Set up later**.
5. **Installing**: runs the provisioning steps with a progress list. A failed row shows its message
   and **Try again** resumes from that step; **Cancel** aborts the active step, stops the server and
   keeps the completed steps so a later start resumes from the first unfinished step. The cancelled
   view offers **Back to welcome** and **Start over**.
6. **Done**: shows the local address, a **Start POP Harness when I sign in** checkbox (on by default)
   and **Open Console**. The checkbox writes `local.startAtLogin`; **Open Console** chooses the local
   server and loads the Console, which signs in automatically (see
   [Console sign-in](#console-sign-in)).

Draft fields (organization name, department name, locale, provider URL and model, model choice) live
in the main-process controller during the session; the ordered provisioning state and the LLM key
are kept on disk as described below.

### Provisioning steps

`desktop/src/main/local-server/provisioner.ts` runs six ordered, idempotent steps. Each child
process runs with the allow-listed environment plus secrets (see
[Security model additions](#security-model-additions)), working directory `<server folder>` and a
timeout (120 s per command; model download 30 min). Status, port, version, last error and
`completedSteps` are persisted in `<server folder>/state.json` after each step, so the wizard
resumes after a cancel or crash.

| Step | What it does |
| --- | --- |
| `check` | Creates `<server folder>/data` and `logs`, ensures `secrets.bin`, runs `poph --config <poph.toml> --version`, runs `poph doctor --json` if `poph.toml` exists, checks ≥ 1 GiB free and a writable folder, selects a free port (preferred stored/config port, then 7480 and 7481–7499, skipping reserved development ports) and records the version. |
| `config` | Chooses/keeps a free port, writes `poph.toml` atomically (`0600`), updates the LLM key in `secrets.bin` when provided and keeps an existing `[admin]` token entry. |
| `migrate` | Runs `poph --config <poph.toml> migrate --json`. |
| `model` | Runs `poph --config <poph.toml> model install --json`; marked skipped when the user chose **Set up later**. |
| `token` | Runs `poph --config <poph.toml> token global --label desktop --json`, stores the token value in `secrets.bin` and writes the `[admin]` block with the Argon2 token hash into `poph.toml`; skipped when a hash and a stored token already exist. |
| `organization` | Runs `poph --config <poph.toml> --offline org show/create --json` and `department list/create --json` for the organization name (slug derived from the name) and default department `Support`; skips what already exists. |

`config` renders `[server] address = "127.0.0.1"` and `port`, `[data] directory = <server
folder>/data`, `[log] level = "info"` and `format = "json"`, an optional `[llm]` block with
`provider = "openai_compativel"`, `url_base`, `key_env = "POPH_DESKTOP_LLM_KEY"` and `model`,
`[auth] mode = "token"`, `[ui] default_locale`, `[media] backend = "disk"` and, after the token
step, `[admin] global_tokens = [{ label = "desktop", hash = "..." }]`. Values are TOML-escaped;
secrets are never written to `poph.toml`.

### Supervisor lifecycle

`desktop/src/main/local-server/supervisor.ts` owns the server child process:

- Spawns `poph --config <poph.toml> serve --stop-on-stdin-eof` with `windowsHide: true`,
  `detached: false`, piped stdio, working directory `<server folder>` and the allow-listed child
  environment with `POPH_CIPHER_KEY` and the optional `POPH_DESKTOP_LLM_KEY`.
- Checks `poph --version` once per start and stores it in `state.json`.
- Before spawning, refuses to start when the configured port is already occupied; a start on an
  occupied port, or a child that exits reporting the port in use, becomes `failed` with error code
  `port_in_use` (other spawn failures record `spawn_failed`).
- Waits up to 25 s after spawning for `GET /healthz` (200) and `GET /admin/v1/ui-config` (200 JSON
  with a string `product_name`), polling every 150 ms with 1 s request timeouts. A timeout stops the
  child and records `health_timeout`.
- States are `stopped`, `starting`, `running`, `restarting` and `failed`. An unexpected exit while
  running restarts with backoff 1, 2, 5, 10 and 30 s; after 5 crashes within 5 minutes the supervisor
  gives up and stays `failed` (`crash_loop`) with the last error.
- Graceful stop closes the child's stdin (which ends `serve --stop-on-stdin-eof`), waits 10 s, sends
  `SIGINT` on Unix (or kills on Windows), waits 2 s and then force-kills. On app quit the stop is
  awaited with a 12 s bound before the process exits. **Quit** from the menu or tray stops the local
  server first.
- Captures stdout and stderr (line-buffered UTF-8) into `<server folder>/logs/poph.log`, redacting
  secret values and token/key patterns, with mode `0600`. Logs rotate at 10 MB into `poph.log`,
  `poph.log.1` and `poph.log.2` (three files). The last 40 lines are kept in memory for the failure
  view; `state.json` records status, port, version, `lastError`, `updatedAt` and `completedSteps`.

The server flag `poph serve --stop-on-stdin-eof` stops gracefully when stdin reaches EOF or errors
(the same path as Ctrl-C); on Unix, `SIGTERM` also stops gracefully. Without the flag, `serve` keeps
its previous behaviour. The local CLI commands are also in the README's CLI table.

### Background mode and start at login

Two settings in `settings.json` (`local.keepRunning`, `local.startAtLogin`) control the app
lifecycle and are changed through `local-settings-set`:

- **Keep running when the window is closed** (`keepRunning`, off by default): closing the window
  hides it instead of quitting when `serverKind` is `local`, `keepRunning` is true and the local
  server is active. The app stays alive with a tray icon where the desktop supports it; its menu
  offers **Open**, **Local server…** and **Quit**. On macOS the Dock icon reopens the window.
  Relaunching the app (single instance) presents the hidden window. **Quit** from the menu, tray or
  app menu stops the local server before the app exits.
- **Start at login** (`startAtLogin`, off by default; turned on by the wizard's Done checkbox):
  launches the app with `--background` at sign-in, so the local server starts with the window
  hidden until the user opens it. On macOS and Windows this uses
  `app.setLoginItemSettings({ openAtLogin, args: ["--background"] })`. On Linux the app writes
  `<config>/autostart/<executableName>.desktop` (`$XDG_CONFIG_HOME` or `~/.config`) with
  `Exec=<APPIMAGE or executable> --background` and removes it when the setting is off.

### Local server page

**Server → Local server…** (only when `server.local: true`) and the offline page's **Local
server…** open `local-server.html`. The page polls `desktop:local-state` every second and offers:

- Status (`Running`, `Stopped`, `Starting…`, `Restarting…`, `Failed to start`), address
  `http://127.0.0.1:<port>`, version, and **Start**, **Stop**, **Restart** (disabled while an action
  runs). A failure shows the server's `lastError` in a banner.
- **Open data folder** and **Open logs folder**.
- **AI provider**: address, model and API key (blank key keeps the stored one). **Save & restart
  server** writes the provider through `local-settings-set` and restarts the server, since changing
  the provider requires a restart.
- **Desktop behavior**: toggles for **Start POP Harness when I sign in** and **Keep running when the
  window is closed**.
- **Access token**: a masked token with **Show access token** / **Hide token** and **Copy token**
  (with a short "Copied" feedback). Revealing calls `local-reveal-token`, which returns the token
  from `secrets.bin` only to a trusted local page; the token is hidden again when the window loses
  focus or the page is hidden. While revealed, a warning reads "Anyone with this token can manage
  your local server. Share only with trusted apps."
- **Switch server mode → Use a remote server instead**: opens a **Stop the local server?** dialog
  (default focused action **Stop**) explaining that stopping frees memory and pauses background
  tasks while local data is kept; confirming stops the local server and opens the connect page.

All actions use the invoke-only IPC channels with the trusted-sender check and argument validation
described in [Security model additions](#security-model-additions). The page has loading and error
states (`common.loadError`, `common.actionFailed`); buttons are disabled while a request runs.

### Console sign-in

When the local server is running and `serverKind` is `local`, the Console loads through the
`consoleHost` v2 bridge, which adds `localSession(): Promise<{ token: string } | null>` to the v1
notification methods. The main-process handler (`desktop/src/main/console-host-session.ts`):

- accepts calls only from the top frame of the Console view and only when the caller's origin
  equals the managed local origin (`http://127.0.0.1:<port>` of the running supervised server);
- requires `serverKind === "local"`, a running supervisor and a stored admin token;
- rate-limits to one token grant per second;
- returns `null` to every other origin, to iframes and to local `app://` pages.

The Console (`console/src/session/`) calls `localSession()` on its login screen when no session
exists, the host version is ≥ 2 and the user has not signed out in this tab (`sessionStorage` key
`poph-console.explicitSignOut`). On a token it signs in exactly like the token form; an explicit
**Sign out** sets the flag, and a successful token/human sign-in clears it. Version-1 hosts, browsers
and fixed-mode remote servers do not get auto sign-in; a remote server still needs its token entered
in the Console.

## Build per platform

Requirements: Node.js ≥ 22.18, pnpm 12, and (for the server binaries and the Rust tests) Rust
1.100.0 pinned by `rust-toolchain.toml`.

```bash
pnpm --dir desktop install --frozen-lockfile
pnpm --dir desktop typecheck
pnpm --dir desktop test
pnpm --dir desktop dev -- --pop-product desktop/products/pop-harness
```

Packaging runs `desktop/scripts/build.sh`, which validates the profile, cleans `desktop/out`, runs
`build:app` and then electron-builder with `desktop/electron-builder.config.mjs`. Nothing is
published.

### Server binaries and target narrowing

The `pop-harness` profile has `server.local = true`, so its build requires
`--server-bin <dir>`: a directory containing `poph` and `poph-extractor` (with the `.exe` suffix for
Windows) built for the target platform. `build.sh` refuses the flag for profiles without
`server.local = true` (such as `test-fixed`). Before building, `server-bin-check.mjs` verifies each
binary's format against the target platform (ELF x86-64 for Linux, Mach-O arm64 for macOS, PE32+
x64 for Windows), prints its size and sha256, copies both files to `extraResources` under
`resources/server/` and sets the executable bit on POSIX. Profiles with `server.local = true` build
only narrowed targets: Linux x64 (AppImage, rpm, deb), macOS arm64 (dmg, zip) and Windows x64
(NSIS). On macOS, when `CSC_LINK` is not set, the app identity is `-` (ad-hoc) and the `afterPack`
hook ad-hoc signs the nested `resources/server/*` binaries with `codesign --force --sign -`; the
Rust binaries need no extra entitlement beyond `build/entitlements.mac.plist`. Fixed-mode profiles
build as before with no server directory.

### Linux

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness --linux --server-bin <dir> --output /tmp/pop-harness-release
bash desktop/scripts/build.sh --product desktop/products/pop-harness --linux --dir --server-bin <dir> --output /tmp/pop-harness-unpacked
```

The installer build produces `AppImage`, `rpm` and `deb`; `--dir` produces the unpacked directory
(`linux-unpacked/`) with the executable, `resources/app.asar`, `resources/product.json`,
`resources/icons/` and `resources/server/poph` plus `poph-extractor`. The default `--output` is
`desktop/release/<profile id>`.

Use a fresh or empty `--output` directory for every installer build. The Linux verification in
`build.sh` selects `*.AppImage` files in the output directory that are newer than the build start
timestamp; an older, newer-stamped artifact in the same folder can otherwise interfere with the
check. The check also extracts the AppImage launcher and desktop entry and refuses any
`--no-sandbox` flag or a launcher that does not require unprivileged user namespaces.

### macOS

Run on a macOS host or the native macOS runner (the Linux host cannot build these targets):

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness --mac --server-bin <dir> --output release/mac
```

For the local-server profile targets are `dmg` and `zip` for arm64, with hardened runtime and
`desktop/build/entitlements.mac.plist`; fixed profiles keep `dmg` and `zip` for x64 and arm64.
Without `CSC_LINK` the build is ad-hoc signed (`identity: "-"`), including the bundled `poph` and
`poph-extractor`; with `CSC_LINK`, the configured identity and `CSC_KEY_PASSWORD` are used.
Notarization runs only when `APPLE_TEAM_ID` is set; it then requires `APPLE_ID` and
`APPLE_APP_SPECIFIC_PASSWORD`. Verify the ad-hoc signature with `codesign -dv` on the app and on
`Contents/Resources/server/poph`.

### Windows

Run on a Windows host or the native Windows runner:

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness --win --server-bin <dir> --output release/win
```

For the local-server profile the target is an NSIS per-user installer for x64
(`oneClick: false`, installation directory selectable); fixed profiles keep x64 and arm64 NSIS. The
app user model id is the profile's `appId`. Signing comes only from the environment
(`WIN_CSC_LINK` or `CSC_LINK`, with `CSC_KEY_PASSWORD`).

### Signing and notarization variables

Placeholders only; no credential is stored in the repository or printed by the scripts:

- macOS notarization: `APPLE_ID`, `APPLE_APP_SPECIFIC_PASSWORD`, `APPLE_TEAM_ID`
- macOS signing: `CSC_LINK`, `CSC_KEY_PASSWORD`
- Windows signing: `WIN_CSC_LINK` (or `CSC_LINK`), `CSC_KEY_PASSWORD`

Without them the build produces unsigned local artifacts (ad-hoc signed on macOS for local-server
profiles). On macOS, notifications require a signed app bundle: an unsigned build can fail to
register with Notification Center and may not show the first-run notification permission prompt.

### Desktop release and portability workflows

Two manual/scheduled workflows build the native artifacts on hosted runners. Neither is part of the
per-pull-request `CI result` gate; both have `permissions: contents: read` and publish nothing.

- `.github/workflows/desktop-release.yml` (`workflow_dispatch` with input `version`, which must
  equal `desktop/package.json`'s version). Matrix: `ubuntu-22.04` (`linux-x86_64`), `macos-15`
  (`macos-arm64`) and `windows-2022` (`windows-x64`). Each job bundles the Console, builds
  `poph`/`poph-extractor` release binaries, runs `node scripts/server-smoke.mjs --extractor-check
  --skip-model`, installs desktop dependencies, typechecks, runs the desktop unit tests on Linux,
  builds with `build.sh --product desktop/products/pop-harness --server-bin`, verifies the macOS
  ad-hoc signature (`codesign -dv` on the app and `Contents/Resources/server/poph`, and
  `codesign --verify --deep --strict`), builds the unpacked Linux app and runs the Electron smoke
  under `xvfb-run`. `scripts/release/collect-desktop-artifacts.mjs` names the assets
  `POP-Harness-Desktop-<version>-linux-x86_64.AppImage`,
  `POP-Harness-Desktop-<version>-macos-arm64.dmg`, `-macos-arm64.zip` and `-windows-x64-setup.exe`,
  plus `SHA256SUMS` and `SIZES.txt`; each platform artifact is uploaded with 14-day retention.
  A final `sign` job on `ubuntu-22.04` GPG-signs a combined `SHA256SUMS` and each asset (see
  [Release signing](#release-signing)).
  Publishing a GitHub release stays a manual step.
- `.github/workflows/server-portability.yml` (`workflow_dispatch`, weekly schedule, and pull
  requests that touch `crates/poph-files/**`, `crates/poph/src/server.rs`,
  `scripts/server-smoke.mjs` or the workflow itself). A `model` job on `ubuntu-22.04` checks that
  `poph model install` downloads the pinned model and tokenizer, caching `.model-cache` by their
  sha256; the `smoke` matrix (`ubuntu-22.04`, `macos-15`, `windows-2022`) builds the Console bundle
  and `cargo build --release --locked -p poph -p poph-files --bins`, runs
  `node scripts/server-smoke.mjs --poph target/release/poph[.exe] --extractor-check --skip-model
  --out smoke-results`, and uploads `poph[.exe]`, `poph-extractor[.exe]`, `results.json`,
  `SHA256SUMS` and `SIZES.txt` as a 7-day artifact per target.

`scripts/server-smoke.mjs` (Node 22, no dependencies) boots a disposable server in a temporary
directory on a free loopback port: token mode, disk media and an unreachable loopback LLM endpoint
(`http://127.0.0.1:9/v1`); runs `doctor --json`,
`migrate --json`, `token global --json`, `org create --offline` and `department create --offline`;
starts `poph serve --stop-on-stdin-eof`; checks `/healthz` (200), `/admin/v1/ui-config`
(`product_name`) and that `/` serves the embedded Console bundle rather than the placeholder page;
optionally verifies `poph-extractor` against tiny PDF and DOCX files; then closes stdin and asserts
a graceful exit 0 within 10 s with the port released. It writes `results.json` and never prints the
token.

Server portability in the Rust crates: `poph-files/src/isolation.rs` applies the extractor memory
limit on Unix (`RLIMIT_AS` plus core-dump off), treats `RLIMIT_AS` as best-effort on macOS (logging
once if it fails) and has no address-space cap on Windows, keeping the time and output limits on all
three; the extractor sibling is resolved with `std::env::consts::EXE_SUFFIX`; `poph serve` supports
`--stop-on-stdin-eof` and graceful shutdown on Unix `SIGTERM`.

### Release signing

Every desktop release built by `.github/workflows/desktop-release.yml` is GPG-signed by a
dedicated release-signing key. The public key is committed at
[`keys/pop-harness-release-signing.asc`](../../keys/pop-harness-release-signing.asc):

- Fingerprint: `3D7AFBF698C4756187B1607B18EC990C79A08AFB` (key id `18EC990C79A08AFB`)
- UID: `POP Harness Release Signing <vallewillian-source@users.noreply.github.com>`
- Created 2026-12-21, expires 2029-12-20

The private key and its passphrase never live in the repository. They are GitHub repository
secrets (`GPG_SIGNING_PRIVATE_KEY` and `GPG_SIGNING_PASSPHRASE`) consumed only by the workflow.
After the three platform jobs finish, a `sign` job on `ubuntu-22.04` imports the private key into a
temporary `GNUPGHOME`, confirms the imported fingerprint equals the one above, downloads the three
platform artifacts, and signs:

- one combined `SHA256SUMS` covering all four release files
  (`POP-Harness-Desktop-<version>-linux-x86_64.AppImage`,
  `POP-Harness-Desktop-<version>-macos-arm64.dmg`,
  `POP-Harness-Desktop-<version>-macos-arm64.zip` and
  `POP-Harness-Desktop-<version>-windows-x64-setup.exe`), in the repository format
  (`<sha256>  <filename>`, two spaces, sorted by filename);
- `SHA256SUMS.asc`, the detached signature of that combined file;
- one detached `.asc` per release file.

Each signature is armored (`gpg --armor --detach-sign`) and verified inside the same job before
anything is uploaded. The job uploads a single artifact named
`POP-Harness-Desktop-<version>-signatures` (14-day retention) containing `SHA256SUMS`,
`SHA256SUMS.asc` and the four per-asset `.asc` files, and prints the fingerprint and the file list
to the job summary. Nothing is published by the workflow; attaching the signatures to a release
stays a manual step, next to the release files.

To verify a downloaded release:

```bash
gpg --import keys/pop-harness-release-signing.asc
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum -c SHA256SUMS
gpg --verify POP-Harness-Desktop-<version>-linux-x86_64.AppImage.asc POP-Harness-Desktop-<version>-linux-x86_64.AppImage
```

Replace the last line's file with the downloaded asset (the `.dmg`, `.zip` or setup `.exe`); each
asset has its own `.asc`. A good verification prints `Good signature from "POP Harness Release
Signing ..."`. `sha256sum -c` needs all four release files next to `SHA256SUMS`.

Rotation: before 2029-12-20, generate a new dedicated key, publish its public key in
`keys/pop-harness-release-signing.asc` in the same repository, update the fingerprint asserted by
the `sign` job and recorded here, and replace the `GPG_SIGNING_PRIVATE_KEY` and
`GPG_SIGNING_PASSPHRASE` repository secrets. Signatures made with the current key stay verifiable
with the public key above.

## Security model

- **Hardened web preferences** for every `webContents`: `contextIsolation: true`,
  `nodeIntegration: false`, `sandbox: true`, `webviewTag: false`, `navigateOnDragDrop: false`,
  `allowRunningInsecureContent: false`, `webSecurity: true`. A global `web-contents-created` guard
  denies `<webview>` attachment.
- **Narrow preload per content role.** The preload (`desktop/src/preload/connect.ts`) that exposes
  `window.desktop` is attached only to the local `app://` pages. Remote Console content in the
  `WebContentsView` gets the separate sandboxed `console-host` preload
  (`desktop/src/preload/console-host.ts`), which exposes only `window.consoleHost` (`version: 2`,
  `isSupported`, `notify`, `onActivate`, `localSession`) and nothing else: no `window.desktop`, no
  `require` and no `process`. Popup windows get no preload. Every `desktop:` and local IPC handler
  first checks that `event.senderFrame.url` is one of the app's own `app://local/*` pages and refuses
  anything else; the `console-host:` handlers check the top frame and configured server origin.
- **Navigation allowlist.** Main-frame navigation and redirects are allowed only to the configured
  server origin and, when `ui-config.login_url` is non-empty, to that origin. Other `http(s)`,
  `mailto:` and `tel:` targets are passed to the OS opener (`shell.openExternal`); other schemes
  (for example `file:`) are denied. `setWindowOpenHandler` routes external `http(s)`, `mailto:` and
  `tel:` targets to the OS opener and denies them in-app; a same-origin `blob:` may open in a child
  window with the same hardened preferences and no preload; everything else is denied.
- **Permissions.** Only requests whose requesting origin is the configured server origin can be
  granted, and only for `notifications`, `clipboard-sanitized-write`, `clipboard-read` and
  `fullscreen`. Device permissions and all other permissions are denied.
- **Local pages CSP.** `app://` responses carry
  `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'none'`
  plus `X-Content-Type-Options: nosniff`, `Referrer-Policy: no-referrer` and `Cache-Control: no-store`.
  The probe and all local-server work run in the main process with `net.fetch` (no cookies sent);
  the local pages need no network access, including `setup.html` and `local-server.html`.
- **Fuses** applied to the packaged binary by electron-builder: `RunAsNode=false`,
  `EnableCookieEncryption=true`, `EnableNodeOptionsEnvironmentVariable=false`,
  `EnableNodeCliInspectArguments=false`, `EnableEmbeddedAsarIntegrityValidation=true`,
  `OnlyLoadAppFromAsar=true`. The embedded ASAR integrity validation is effective on macOS and
  Windows. Read the fuses of an artifact with:

  ```bash
  pnpm --dir desktop exec electron-fuses read --app <unpacked>/<executableName>
  ```

- **Certificates.** Default Electron certificate handling; there is no `certificate-error` override
  and no `--ignore-certificate-errors`.
- **Sandbox.** The app is never launched with `--no-sandbox`. On Linux the renderer needs
  unprivileged user namespaces; the AppImage launcher refuses to start without them and
  `build.sh` refuses an AppImage whose launcher or desktop entry contains `--no-sandbox`.
- **Single instance and cookies.** A second launch focuses the existing window. Cookies are flushed
  on `before-quit`. The user agent appends `PopHarnessDesktop/<version> (<profile id>)`.

## Security model additions

The managed local server adds a local secret store, a child-process environment allow-list, a
loopback binding and one narrowly scoped bridge method:

- **Secret storage (`<server folder>/secrets.bin`).** The file is a schema-1 JSON envelope
  `{ schema, backend, payload }` with backend `safe_storage` (encrypted with Electron
  `safeStorage`, backed by the OS keyring: Keychain, DPAPI, libsecret/KWallet) or `file_0600`
  (base64 plain text, owner-only `0600`). The app chooses `file_0600` when `safeStorage` is
  unavailable, reports encryption as unavailable, or reports the Linux `basic_text` backend; the
  provisioning result reports this fallback as `fallbackNotice`. The file is written through a temporary
  file with fsync and rename, mode `0600`, in a `0700` folder. It holds the cipher key
  (`POPH_CIPHER_KEY`, 32 random bytes base64, generated once and never rotated), the model API key
  and the local admin token. Secrets never appear in `poph.toml`, `state.json`, `settings.json`,
  logs, child arguments or the Console; the only path that returns the admin token beyond the
  token step is the trusted-page `local-reveal-token` action and the origin-bound `localSession`
  bridge.
- **Token hash only in `poph.toml`.** The `[admin]` entry stores the Argon2 hash generated by
  `poph token global`, labelled `desktop`; the token value lives only in `secrets.bin`. `poph.toml`
  is written atomically with mode `0600`, and `state.json` and `settings.json` are `0600` too.
- **Child environment allow-list.** `desktop/src/main/local-server/child-env.ts` builds the child
  environment from `PATH`, `HOME`, `TMP`, `TEMP`, `LANG` and `LC_ALL` (plus `TMPDIR` on POSIX, and
  `USERPROFILE`, `LOCALAPPDATA`, `APPDATA`, `SystemRoot`, `windir` and `PATHEXT` on Windows). It
  then adds
  only `POPH_CIPHER_KEY` and the LLM key (default name `POPH_DESKTOP_LLM_KEY`; the name must be a
  valid environment variable and must not collide with the allow-list or the cipher key). It never
  inherits `NODE_OPTIONS`, Electron variables or the rest of the parent environment.
- **Loopback only.** `poph.toml` always renders `[server] address = "127.0.0.1"`. Port selection
  starts at 7480 and fails over to 7481–7499, skipping reserved development-stack ports (5432,
  6379, 8045, 8081, 8098, 8110, 9000, 9001, 5232, 18491, 18493, 18495, 18496, 18795, 18796, 18797).
  The local server has no TLS, LAN bind or Internet exposure.
- **`consoleHost` v2 `localSession` is origin-bound.** The main-process handler
  (`desktop/src/main/console-host-session.ts`) checks that the sender is the top frame
  (`senderFrame.parent` is null and `sender.mainFrame` matches), that the frame origin equals the
  managed local origin (`http://127.0.0.1:<port>` while the supervisor is running), that
  `serverKind` is `local` and that a token exists in `secrets.bin`. It refuses iframes and other
  origins, returns `null` for fixed/remote configurations, and grants at most one token per second.
  The local pages do not receive `window.consoleHost`; the remote Console does not receive
  `window.desktop`. The notification methods stay bound to the configured server origin as before.
- **Local IPC surface and pages.** `setup.html` and `local-server.html` are served through the same
  `app://` protocol handler with `connect-src 'none'`; the renderer only calls
  `window.desktop`. The invoke-only channels (`desktop:local-state`, `local-check`, `local-run-step`,
  `local-cancel`, `local-settings-get`, `local-settings-set`, `local-start`, `local-stop`,
  `local-restart`, `local-reveal-token`, `local-open-folder`, `desktop:local-test-llm`, `choose`,
  `desktop:back-to-choice`) enforce the `app://local/*` trusted-sender check and validate
  arguments (step ids, provider URL, model, key and locale lengths, boolean settings, folder kinds).
- **Log and error redaction.** Captured logs replace the current secret values and patterns for
  JSON secrets, `key=value` entries, authorization headers, bearer/basic tokens, JWTs and private
  keys before writing; the server smoke's `results.json` redacts the disposable token. On macOS the
  app and the nested server binaries are ad-hoc signed; on Windows the binaries are unsigned. The
  release assets ship with `SHA256SUMS`; notarization and paid signing are listed under
  [Not included](#not-included).

## Sessions and notifications

- **Sessions follow the browser, with automatic local sign-in.** Account sessions (servers
  configured for account login) persist across relaunch through the `pop_auth_refresh` cookie.
  Token logins on remote servers are kept in the Console's `sessionStorage` (the token scope is per
  window), so they are gone after the app quits or its window is recreated, exactly like closing a
  browser tab. For the app-managed local server, the Console obtains the token from
  `window.consoleHost.localSession()` (v2) on the login screen and signs in automatically, except in
  a tab where the user signed out (the `poph-console.explicitSignOut` flag); see
  [Console sign-in](#console-sign-in).
- **Accepted limitation — Change server in a token-login Console.** Choosing **Change server…**
  closes the Console view. **Cancel** returns to the Console in a fresh view, so a remote token
  session is no longer there and the installation token must be entered again; account sessions
  still persist through the refresh cookie. A local server Console signs itself in again through
  `localSession`. This is the current D6 parity position and remains open for a later change.
- **Native notifications.** The desktop app uses a narrow main-process bridge instead of Web Push.
  The remote preload exposes `window.consoleHost` version 2: `version` (`2`),
  `isSupported(): Promise<boolean>`, `notify({title, body, tag, url, silent}): Promise<boolean>`,
  `onActivate(callback): () => void` and `localSession(): Promise<{ token: string } | null>`. The
  notification methods accept `console-host:is-supported` and `console-host:notify` only from the
  top frame whose origin equals the configured server origin; iframe senders, other origins and
  local app pages are refused. `notify` validates title (≤ 120 characters), body (≤ 240 characters),
  tag (`^[A-Za-z0-9:_-]{1,64}$`) and url (a same-origin path starting with a single `/`; `//host`,
  absolute URLs and other schemes are refused), allows at most 10 notifications per 10 s per sender,
  uses only the bundled product icon (`icons/icon.png` from the profile resources) and replaces any
  live notification with the same tag. The Console builds the localized title and body; the bridge
  adds no customer data.
- **Notification clicks.** Each notification is bound to the originating server origin and top
  frame. Clicking restores, shows and focuses the window, calls `app.focus({ steal: true })` on
  macOS and `flashFrame` on Windows, then sends `console-host:activate` with the validated path to
  that notification's `webContents` only. Before sending, the main process revalidates that the
  configured server origin is unchanged, the live main frame is the same frame, and the
  `webContents` is still on the server origin; stale clicks (for example after navigating to the
  login origin or after a server-origin change) are discarded without activation. The Console
  listens through `consoleHost.onActivate` and routes the path in-app.
- **Retention.** At most 16 live notifications are retained (LRU); eviction, replacement, `close`,
  `failed` and `webContents` destruction close or release stale entries so late callbacks cannot
  activate a replacement notification or tag.
- **Platform setup.** Windows calls `app.setAppUserModelId(profile.appId)` at startup so toasts match
  the NSIS shortcut AUMID (the `appId` in `product.json`). Linux relies on the `desktopName` already
  generated from `executableName`. macOS needs no additional entitlement for a non-sandboxed app,
  but the app bundle must be code-signed (see Signing and notarization variables) before macOS
  registers it with Notification Center and shows the first-run permission prompt; an unsigned
  build can fail notification delivery. After signing, the system asks for notification permission
  the first time the app shows a notification (System Settings ▸ Notifications changes it later).
- **Smoke fake notifier.** The local smoke suite uses an environment-guarded fake notification
  backend. A smoke environment variable selects a JSON-lines log sink; the fake is active only
  when that variable is set and the app is unpacked or launched with the explicit
  `--pop-smoke-notifier` flag, so a packaged build ignores it and a web page cannot enable it.
  The fake records `show`, `click`, `close` and `failed` entries and exposes a main-process click
  simulator only to the smoke driver.

## Local smoke suite

`desktop/scripts/smoke.sh` proves the shell end to end on this host with a disposable token-mode
`poph` server and Playwright's `_electron`:

```bash
bash desktop/scripts/smoke.sh --poph <poph-binary> [--app <unpacked dir>] [--out <dir>]
```

- Without `--app`, the script builds the unpacked app from `desktop/products/pop-harness` with
  `desktop/scripts/build.sh --product desktop/products/pop-harness --linux --dir --server-bin
  <dir of the --poph binary> --output <temp dir>`. The directory next to `--poph` must contain
  `poph-extractor`. `--app` accepts an existing unpacked directory built from
  `desktop/products/pop-harness` (`--dir`), and requires `resources/app.asar` and the `pop-harness`
  executable. The local-server scenarios use their own temporary `--pop-server-data` folders and
  the `--poph` binary, with `--poph`/`--server-bin` passed through to the specs.
- The disposable server uses a fresh `mktemp -d` root with its own `poph.toml`, data directory,
  isolated `HOME`, disposable keys and a disposable global token, on a free loopback port. The
  script refuses output and temporary paths under `~/.cache/poph-local-stack` and
  `~/.config/poph-local-stack`; the `poph` binary itself may be executed read-only from anywhere,
  including a previously built or cached binary. At start it requires `GET /healthz` (200) and
  `GET /admin/v1/ui-config` with a string `product_name`.
- A fake `xdg-open` (and `open`) is prepended to `PATH`; it only appends its arguments to a log
  file, so external links never open the user's browser. The log is copied to `<out>/opener.log`.
- The smoke passes the fake-notifier log variable to every unpacked launch so the fake
  notification backend records JSON lines; DSK-13 copies the sink to `<out>/notifier.log`. A
  packaged build ignores the variable unless `--pop-smoke-notifier` is passed explicitly.
- The fixed-mode check copies `desktop/products/test-fixed` to a temporary directory and replaces
  `server.url` with the disposable server origin; the committed profile is never modified. The
  generic prompt profile used by the connect scenarios is copied with `server.local` removed.
- Every spec runs with its own `--pop-user-data` directory under a temporary root, on `DISPLAY`
  (default `:0`), with `chromiumSandbox: true`; `--no-sandbox` is never passed. On success the
  temporary root is removed; on failure it is kept and its path is printed for inspection.
- Dependencies must already be installed (`pnpm --dir desktop install --frozen-lockfile`); the
  script fails with that instruction if `desktop/node_modules` is missing.

Outputs under `--out` (default `desktop/smoke/.output/`, gitignored):

- `results.json` — schema, generated time, output directory, disposable server details (mode
  `token`, origin, binary path), app details (Electron version, ASAR path, profile paths) and
  `results`: one entry per spec with `id`, `title`, `status`, `pass`, `error` (token redacted),
  `durationMs`, `screenshots` (paths relative to the output directory) and `serverProfile`
  (`prompt` or `fixed`).
- `screenshots/` — Dark and Light captures of connect (`dsk-01-connect-*.png`), Console login
  (`dsk-03-login-*.png`) and offline (`dsk-06-offline-*.png`); the local-server specs add both
  themes of the choice, wizard, Local server page and offline link.
- `fuses.txt` — `@electron/fuses read` output for the packaged executable of the unpacked app.
- `opener.log` — external URLs that the fake opener recorded.
- `notifier.log` — fake notification `show`, `click` and `close` records written by DSK-13.
- `poph/poph-<port>.log` — migration and server log of the disposable `poph`.

### How the smoke launches the app

The packaged binary ships with `EnableNodeCliInspectArguments=false`, so Electron ignores
`--inspect` on that binary and Playwright's `_electron` cannot attach its main-process Node
inspector to it. The smoke therefore launches the built `<app>/resources/app.asar` with the pinned
Electron 45.8.2 from `desktop/node_modules/electron` through Playwright `_electron` (dev-style
profile from `--pop-product`, isolated `--pop-user-data`, `chromiumSandbox: true`). The packaged
binary itself is still checked: `build.sh --dir` builds and verifies it, and `smoke.sh` records its
fuses in `fuses.txt`.

### Specs

| ID | Check |
| --- | --- |
| DSK-01 | First run with fresh user data shows the local connect page (no Console page). |
| DSK-02 | Invalid input (`ftp://...`, a path) and a local HTTP server that answers 200 without a Harness `ui-config` are refused with the typed messages. |
| DSK-03 | A valid disposable server opens the Console token login; Dark/Light screenshots. |
| DSK-04 | Relaunch with the same `--pop-user-data` opens the Console directly; `settings.json` holds the origin with mode `0600`; connect page is not shown. |
| DSK-05 | Menu **Change server…** opens the connect page prefilled with the saved origin and no remote view; **Cancel** returns to the Console and reattaches the remote view. |
| DSK-06 | Stopping the server and reloading shows the offline page; Dark/Light screenshots; offline **Change server** opens the connect page and **Cancel** returns to offline; restarting the server recovers through the 10 s automatic retry. |
| DSK-07 | `window.open` and a `target="_blank"` foreign link create no new `BrowserWindow` and reach the fake `xdg-open` log. |
| DSK-08 | `location.href` and a same-tab link to a foreign origin stay on the Console origin and reach the fake opener; `file:` is denied without opening anything. |
| DSK-09 | The remote Console has `window.consoleHost` with exactly `version` (`2`), `isSupported`, `notify`, `onActivate` and `localSession`, and `window.desktop`, `require` and `process` are `undefined`; the local page has `window.desktop` and no `window.consoleHost`. |
| DSK-10 | Renderers run sandboxed. On Linux the probe checks that the app has no `no-sandbox` switch, main `argv` has no `--no-sandbox`, and every renderer (`webContents.getOSProcessId()`) has `/proc/<pid>/status` with `NoNewPrivs: 1`, `Seccomp: 2`, a nested `NSpid`, `CapEff: 0000000000000000`, and `/proc/<pid>/cmdline` with `--enable-sandbox` and without `--no-sandbox`. On macOS/Windows it checks `app.getAppMetrics()` reports `sandboxed: true` for the renderer processes (`ProcessMetric.sandboxed` is not populated on Linux). |
| DSK-11 | A temporary copy of `desktop/products/test-fixed` pointing at the disposable server opens the Console directly, with no connect page, no **Server** menu and no `change-server` menu item; the user agent carries `(test-fixed)`. |
| DSK-12 | Signing in with the disposable global token reaches the Console (`/orgs`, Companies); after relaunch with the same user data the login screen is back and `sessionStorage` is empty (D6 parity). |
| DSK-13 | `window.consoleHost.notify` from the remote Console writes a `show` record to the fake notifier sink with the bundled icon and rejects an off-origin URL; a simulated click writes a `click` record and sends the path to the page through `consoleHost.onActivate`. |
| DSK-14 | A clean profile on the `pop-harness` profile shows the choice page in both themes. |
| DSK-15 | Local setup with the fake OpenAI-compatible LLM stub and the search model skipped ends on the Console signed in, `/healthz` returns 200 and the agent test chat returns the stub reply. |
| DSK-16 | Relaunch with the same user and server folders opens the Console signed in without setup; Quit leaves no `poph` process and frees the port. |
| DSK-17 | Switching local → remote against a disposable remote server with the Stop dialog reaches the remote Console; returning to local starts it without reinstalling. |
| DSK-18 | A forced setup failure (port busy or a fake failing step) shows Retry and recovers. |
| DSK-19 | A schema-1 `settings.json` with a remote server opens that server with no setup page. |

The smoke never starts, stops or reconfigures another server, never opens the user's browser, and
keeps its files inside the temporary root and the output directory.

## Smoke DSK-14..19

DSK-01 to DSK-13 cover the remote-server shell; DSK-14 to DSK-19 cover the pre-onboarding choice,
the managed local server and the upgrade path. Their spec files are
`desktop/smoke/specs/dsk-14-choice.spec.ts` through `dsk-19-upgrade.spec.ts`, with the harness
helpers under `desktop/smoke/harness/**` (temporary `--pop-user-data` and `--pop-server-data`
folders, the fake OpenAI-compatible SSE stub `smoke/fake-llm.mjs`, and a `poph` process check) and
`desktop/scripts/smoke.sh` passing `--poph` and `--server-bin` through. The scenarios:

- **DSK-14:** a clean profile on the `pop-harness` profile shows the choice page; Dark and Light
  screenshots are captured.
- **DSK-15:** local setup with the fake LLM stub and the "configure later"/"skip model" path ends on
  the Console signed in, `/healthz` returns 200, and a test chat with the agent returns the stub
  reply.
- **DSK-16:** relaunching with the same `--pop-user-data` and `--pop-server-data` directories opens
  the Console signed in without the setup page; Quit leaves no `poph` process and the port closed.
- **DSK-17:** switching from local to a disposable remote server through the Stop dialog reaches the
  remote Console; switching back to local starts the server without reinstalling.
- **DSK-18:** a setup failure (the port forced busy, or a fake failing step) shows **Try again** and
  recovers.
- **DSK-19:** a schema-1 `settings.json` pointing at a remote server opens that server directly with
  no setup page.

The scenarios above are the contract fixed for this suite; the spec files, helper names and
assertions land with the parallel Electron smoke change and may shift slightly when it lands, in
which case the shipped specs and this page follow them together.

## Troubleshooting

- **Dependencies missing** — run `pnpm --dir desktop install --frozen-lockfile`. The Electron binary
  is downloaded locally for the smoke (`~/.cache/electron` is used when available); CI jobs set
  `ELECTRON_SKIP_BINARY_DOWNLOAD=1` and do not launch Electron.
- **Generic icon or wrong window class on Wayland** — the packaged desktop entry sets
  `StartupWMClass=<executableName>` and `desktopName` is `<executableName>.desktop`. A local
  installation must install the `.desktop` file and the hicolor icons for the same executable name;
  after installing, log out and back in (or restart the shell). Removing a stale `.desktop` entry
  with the old class prevents a duplicate icon.
- **Sandbox errors on Linux** — the renderer sandbox relies on unprivileged user namespaces. Check
  `unshare -Ur true`. If it fails, enable user namespaces on the host; do not work around it with
  `--no-sandbox`. Run the AppImage through its `AppRun` launcher (or install the `rpm`/`deb`). The
  AppImage launcher refuses to start when `unshare -Ur true` fails.
- **AppImage does not start because FUSE is missing** — install FUSE 2 (`libfuse2`), or extract the
  image with `<file>.AppImage --appimage-extract` and run `squashfs-root/AppRun`.
- **Local server fails with `port_in_use`** — the configured port in `<server folder>/poph.toml`
  (from the server page's address) is occupied by another process; close it and use **Start** or
  **Restart** on the Local server page. The setup check picks the first free port in 7480–7499
  (excluding the reserved development ports); rerun setup after freeing a port.
- **Secrets fallback on Linux** — when Electron's `safeStorage` is unavailable or reports the
  `basic_text` backend (no keyring), `<server folder>/secrets.bin` is written as `file_0600`
  (owner-only, unencrypted payload). Install and unlock a keyring (libsecret/KWallet) for OS
  encryption, and restrict access to the server folder.
- **Model download failed** — the Installing row fails with the command output and **Try again**
  resumes; the model command has a 30-minute timeout and needs internet. A skipped model leaves
  knowledge-base and product search off while the server and Console work; install it later with
  `poph --config <poph.toml> model install`.
- **Local server keeps running after closing the window** — **Keep running when the window is
  closed** is on and the local server is active; reopen from the tray or relaunch the app, and use
  **Quit** to stop the server. On desktops without a tray (some GNOME setups), the app can be
  reopened by launching it again.
- **Disposable `poph`** — pass any `poph` 0.1.x binary with `--poph`. Build one from the repository
  with `cargo build --release -p poph` and pass `target/release/poph`. The smoke starts it with a
  temporary config, data directory and isolated `HOME`, and stops it on exit.
- **Smoke fails** — the script prints the kept temporary root path. Inspect
  `<root>/playwright-results/` for the failing spec context and `<out>/poph/`. The error message
  also appears in `<out>/results.json` with any disposable token redacted.
- **AppImage verification in `build.sh`** — use a fresh `--output` directory per installer build;
  the verification selects `*.AppImage` newer than the build start timestamp in that directory.
- **Fixed-mode test profile** — never edit `desktop/products/test-fixed/product.json` to point
  somewhere real; copy the directory and substitute the URL, as the smoke does.

## Not included

Not in this version; each item is deferred rather than a defect:

- OS-native always-on service (systemd user unit with linger, launchd, Windows service) that serves
  without the desktop app running or without a signed-in user.
- LAN/Internet exposure with TLS and firewall rules; WhatsApp through an Evolution bundle (Node,
  Postgres, Redis).
- Auto-update; Apple notarization and Windows code signing with paid certificates.
- Backup/restore and "remove all data" screens (`poph backup` exists and is documented).
- Linux arm64, macOS x64 and Windows arm64 builds of the local-server package; download-on-demand
  server updates.
- Multiple local servers, multiple saved servers or multi-window multi-server support; a
  web-hosted address screen; email/password accounts on the local server.
- Publishing or signing credentials in the repository or in the desktop workflows.
