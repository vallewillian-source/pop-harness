# Desktop app (Electron)

The desktop app wraps the POP Harness Console in a hardened Electron window. One shell is built from
a **product profile**: the profile supplies the name, app id, executable, icons and the server mode
(`prompt` or `fixed`). The POP Harness profile lives in `desktop/products/pop-harness/`; another
product ships its own profile and icons in its own repository and reuses this shell.

The shell does not re-implement the Console. It loads the server's own Console URL at the top level
of a hardened window, so login, cookies, SSE, modules and access rules are exactly those of the
server at that origin. Local pages served by the app itself (`app://local/connect.html` and
`app://local/offline.html`) cover choosing the server address and the offline state.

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
| `server` | `{ "mode": "prompt" }` or `{ "mode": "fixed", "url": "<http(s) origin>" }` |

`icons/` holds `icon.png` (1024×1024), `icon-512.png` (512×512), `icon.ico` (16–256 px),
`icon.icns` (16–1024 px) and optionally `icon.svg`. Verify a profile with:

```bash
node desktop/scripts/product-check.mjs desktop/products/pop-harness
```

Committed profiles:

- `desktop/products/pop-harness/` — the POP Harness app in `prompt` mode.
- `desktop/products/test-fixed/` — a generic `fixed`-mode profile with placeholder URL
  `http://127.0.0.1:1`. It is never released; the smoke copies it to a temporary directory and
  substitutes the disposable server URL.

### Server modes

- **prompt** — first launch shows the connect page. The input accepts `host`, `host:port` or an
  `http(s)://` origin; a bare loopback/private host defaults to `http`, any other host to `https`.
  Paths, queries, fragments and credentials are refused, and plain `http` to a non-loopback host
  shows a warning. Saving probes `GET <origin>/healthz` (200) and
  `GET <origin>/admin/v1/ui-config` (JSON with a string `product_name`), each with a 5 s timeout,
  writes the origin to `settings.json` and loads the Console. The menu item **Change server…**
  reopens the connect page prefilled with the saved value; **Cancel** returns to the Console.
- **fixed** — the origin comes only from the profile's `server.url`. There is no connect page, no
  **Change server…** menu item and no environment or flag override.
- **offline** — a main-frame load failure (or a failed start probe) shows the offline page with the
  address, **Try again** and, in prompt mode, **Change server**. While the page is visible the app
  retries automatically every 10 s.

Settings live in `<userData>/settings.json` (schema 1, written atomically with mode `0600` on
POSIX). `--pop-user-data=<dir>` sets `userData` before ready for tests and side-by-side runs.

### Background mode and start at login (local server)

With a local server (`server.local` profile, `serverKind: "local"`), two settings in
`settings.json` (`local.startAtLogin`, `local.keepRunning`, changed through the
`desktop:local-settings-set` IPC) control the app lifecycle:

- **Keep running when the window is closed** — closing the window hides it instead of quitting
  while the local server is running. The app stays alive with a tray icon (where the desktop
  supports it) whose menu offers **Open**, **Local server…** and **Quit**; on macOS the Dock icon
  reopens the window. Relaunching the app (single instance) presents the hidden window. **Quit**
  from the menu or the tray stops the local server gracefully before the app exits.
- **Start at login** — launches the app with `--background` at sign-in: the local server starts
  but the window stays hidden until the user opens it. On macOS and Windows this uses
  `app.setLoginItemSettings({ openAtLogin, args: ["--background"] })`; on Linux the app writes
  `~/.config/autostart/<executableName>.desktop` (honoring `XDG_CONFIG_HOME`) with
  `Exec=<APPIMAGE or executable> --background` and removes it when the setting is off.

## Build and run

Requirements: Node.js ≥ 22.18, pnpm 12.

```bash
pnpm --dir desktop install --frozen-lockfile
pnpm --dir desktop typecheck
pnpm --dir desktop test
pnpm --dir desktop dev -- --pop-product desktop/products/pop-harness
```

Packaging runs `desktop/scripts/build.sh`, which validates the profile, cleans `desktop/out`, runs
`build:app` and then electron-builder with `desktop/electron-builder.config.mjs`. Nothing is
published.

### Linux

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness --linux --output /tmp/pop-harness-release
bash desktop/scripts/build.sh --product desktop/products/pop-harness --linux --dir --output /tmp/pop-harness-unpacked
```

The installer build produces `AppImage`, `rpm` and `deb`; `--dir` produces the unpacked directory
(`linux-unpacked/`) with the executable, `resources/app.asar`, `resources/product.json` and
`resources/icons/`. The default `--output` is `desktop/release/<profile id>`.

Use a fresh or empty `--output` directory for every installer build. The Linux verification in
`build.sh` selects `*.AppImage` files in the output directory that are newer than the build start
timestamp; an older, newer-stamped artifact in the same folder can otherwise interfere with the
check. The check also extracts the AppImage launcher and desktop entry and refuses any
`--no-sandbox` flag or a launcher that does not require unprivileged user namespaces.

### macOS

Run on a macOS host (the Linux host cannot build these targets):

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness --mac --output release/mac
```

Targets are `dmg` and `zip` for `x64` and `arm64`, with hardened runtime and
`desktop/build/entitlements.mac.plist`. Notarization runs only when `APPLE_TEAM_ID` is set; it then
requires `APPLE_ID` and `APPLE_APP_SPECIFIC_PASSWORD`. A signing identity is taken from `CSC_LINK`
and `CSC_KEY_PASSWORD` when `CSC_LINK` is non-empty.

### Windows

Run on a Windows host:

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness --win --output release/win
```

Targets are NSIS assisted per-user installers for `x64` and `arm64`; the app user model id is the
profile's `appId`. Signing comes only from the environment (`WIN_CSC_LINK` or `CSC_LINK`, with
`CSC_KEY_PASSWORD`).

### Signing and notarization variables

Placeholders only; no credential is stored in the repository or printed by the scripts:

- macOS notarization: `APPLE_ID`, `APPLE_APP_SPECIFIC_PASSWORD`, `APPLE_TEAM_ID`
- macOS signing: `CSC_LINK`, `CSC_KEY_PASSWORD`
- Windows signing: `WIN_CSC_LINK` (or `CSC_LINK`), `CSC_KEY_PASSWORD`

Without them the build produces unsigned local artifacts. On macOS, notifications require a signed
app bundle: an unsigned build can fail to register with Notification Center and may not show the
first-run notification permission prompt.

## Security model

- **Hardened web preferences** for every `webContents`: `contextIsolation: true`,
  `nodeIntegration: false`, `sandbox: true`, `webviewTag: false`, `navigateOnDragDrop: false`,
  `allowRunningInsecureContent: false`, `webSecurity: true`. A global `web-contents-created` guard
  denies `<webview>` attachment.
- **Narrow preload per content role.** The preload (`desktop/src/preload/connect.ts`) that exposes
  `window.desktop` is attached only to the local `app://` pages. Remote Console content in the
  `WebContentsView` gets the separate sandboxed `console-host` preload
  (`desktop/src/preload/console-host.ts`), which exposes only `window.consoleHost` (`version: 1`,
  `isSupported`, `notify`, `onActivate`) and nothing else: no `window.desktop`, no `require` and
  no `process`. Popup windows get no preload. Every `desktop:` IPC handler first checks that
  `event.senderFrame.url` is one of the app's own `app://local/*` pages and refuses anything else;
  the `console-host:` handlers check the top frame and configured server origin.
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
  The probe runs in the main process with `net.fetch` (no cookies sent), so the local pages need no
  network access.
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

## Sessions and notifications

- **Sessions follow the browser.** Account sessions (servers configured for account login) persist across
  relaunch through the `pop_auth_refresh` cookie. Token logins are kept in the Console's
  `sessionStorage` (the token scope is per window), so they are gone after the app quits or its
  window is recreated, exactly like closing a browser tab.
- **Accepted limitation — Change server in a token-login Console.** Choosing **Change server…**
  closes the Console view. **Cancel** returns to the Console in a fresh view, so the token session
  is no longer there and the installation token must be entered again; account sessions still
  persist through the refresh cookie. This is the current D6 parity position and remains open for
  a later change.
- **Native notifications.** The desktop app uses a narrow main-process bridge instead of Web Push.
  The remote preload exposes `window.consoleHost` version 1: `version` (`1`),
  `isSupported(): Promise<boolean>`, `notify({title, body, tag, url, silent}): Promise<boolean>` and
  `onActivate(callback): () => void`. The main process accepts `console-host:is-supported` and
  `console-host:notify` only from the top frame whose origin equals the configured server origin;
  iframe senders, other origins and local app pages are refused. `notify` validates title
  (≤ 120 characters), body (≤ 240 characters), tag (`^[A-Za-z0-9:_-]{1,64}$`) and url (a
  same-origin path starting with a single `/`; `//host`, absolute URLs and other schemes are
  refused), allows at most 10 notifications per 10 s per sender, uses only the bundled product icon
  (`icons/icon.png` from the profile resources) and replaces any live notification with the same
  tag. The Console builds the localized title and body; the bridge adds no customer data.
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

- Without `--app`, the script builds the unpacked app with
  `desktop/scripts/build.sh --product desktop/products/pop-harness --linux --dir` into a fresh
  temporary output directory. `--app` accepts an existing unpacked directory built from
  `desktop/products/pop-harness` (`--dir`), and requires `resources/app.asar` and the `pop-harness`
  executable.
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
  `server.url` with the disposable server origin; the committed profile is never modified.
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
  (`dsk-03-login-*.png`) and offline (`dsk-06-offline-*.png`).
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
| DSK-09 | The remote Console has `window.consoleHost` with exactly `version`, `isSupported`, `notify` and `onActivate` (version `1`), and `window.desktop`, `require` and `process` are `undefined`; the local page has `window.desktop` and no `window.consoleHost`. |
| DSK-10 | Renderers run sandboxed. On Linux the probe checks that the app has no `no-sandbox` switch, main `argv` has no `--no-sandbox`, and every renderer (`webContents.getOSProcessId()`) has `/proc/<pid>/status` with `NoNewPrivs: 1`, `Seccomp: 2`, a nested `NSpid`, `CapEff: 0000000000000000`, and `/proc/<pid>/cmdline` with `--enable-sandbox` and without `--no-sandbox`. On macOS/Windows it checks `app.getAppMetrics()` reports `sandboxed: true` for the renderer processes (`ProcessMetric.sandboxed` is not populated on Linux). |
| DSK-11 | A temporary copy of `desktop/products/test-fixed` pointing at the disposable server opens the Console directly, with no connect page, no **Server** menu and no `change-server` menu item; the user agent carries `(test-fixed)`. |
| DSK-12 | Signing in with the disposable global token reaches the Console (`/orgs`, Companies); after relaunch with the same user data the login screen is back and `sessionStorage` is empty (D6 parity). |
| DSK-13 | `window.consoleHost.notify` from the remote Console writes a `show` record to the fake notifier sink with the bundled icon and rejects an off-origin URL; a simulated click writes a `click` record and sends the path to the page through `consoleHost.onActivate`. |

The smoke never starts, stops or reconfigures another server, never opens the user's browser, and
keeps its files inside the temporary root and the output directory.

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

No auto-update, publishing or signing credentials, web-hosted address screen,
multiple saved servers or multi-window multi-server support. macOS and Windows targets are
configured and documented here but are built on their own hosts, not on Linux.
