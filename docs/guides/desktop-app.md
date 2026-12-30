# Desktop app

The desktop app wraps the POP Harness Console in a Tauri 2 window for Linux x64, macOS arm64 and
Windows x64. One package under `desktop/` builds the app from a **product profile**: `product.json`
supplies the name, identifier, executable, icons and server mode (`prompt` or `fixed`, optionally with
a managed local server). The POP Harness profile lives in `desktop/products/pop-harness/`; another
product ships its own profile and icons in its own repository and reuses this shell. The
[desktop install guide](../getting-started/desktop.md) is the user-facing path.

Code: `desktop/` (its own Cargo workspace with `Cargo.lock`, excluded from the root workspace),
`desktop/scripts/` and `desktop/smoke/`. CI: `.github/workflows/ci.yml` (`Desktop` and
`desktop-portability` jobs). Release build: `.github/workflows/desktop-release.yml`.

## Architecture

The shell is a Rust port with the renderer reused. `desktop/src/renderer/` is built unchanged with
`desktop/vite.renderer.config.ts` and served as the frontend. The bridge contracts stay
`window.desktop` and `window.consoleHost` version 2 from `desktop/src/shared/bridge.ts`.

`desktop/` is a Cargo workspace with two crates and one pnpm workspace package:

| Path | Role |
| --- | --- |
| `desktop/core` (`poph-desktop-tauri-core`) | Pure logic with no GTK or Tauri dependency: product profile, settings, URL normalization, probe, shell state machine, navigation and permission guards, locale, geometry, notifications rules, background and autostart, the local server (`local/`: paths, binaries, child environment, `poph.toml`, port policy, secrets, logs, provisioner, supervisor, controller, LLM connection test). Unit-tested in CI without GTK. |
| `desktop/app` (`poph-desktop-tauri-app`) | Tauri glue and the `pop-harness` binary: window and `WebviewWindow` build, IPC commands, runtime capabilities, menu, tray, notifications backend, downloads, single instance, window state, title sync, background and quit handling. The binary also embeds `desktop/app/gen/bridge-init.js`. |
| `desktop/web` (`@vallewillian-source/pop-harness-desktop-tauri-web`) | TypeScript bridge shims for `window.desktop` and `window.consoleHost`, typed against `desktop/src/shared/bridge.ts` and bundled by `desktop/web/scripts/build.mjs` into the committed `desktop/app/gen/bridge-init.js`. `bash desktop/scripts/typecheck.sh` runs `build.mjs --check` and fails when the committed bundle is stale. |
| `desktop/scripts/` | `build.sh`, `tauri-config.mjs`, `fix-appimage.sh`, `install-appimage.sh`, `product-check.mjs`, `server-bin-check.mjs`, `icons.mjs`, `test.sh`, `typecheck.sh`, `smoke.sh` and the script tests. |

The app has one `main` window with one webview (default 1440×900, minimum 960×640). Local pages are
served at `tauri://localhost` on Linux and macOS and `http://tauri.localhost` on Windows
(`desktop/local-origins.json`): `connect.html`, `offline.html`, `setup.html` and
`local-server.html`. The remote Console is loaded top-level from its server origin. There is no
proxying and no custom protocol for the Console, so login, cookies, SSE, modules and access rules are
those of the server at that origin.

### Product profile

A profile is a directory with `product.json` and an `icons/` folder. Build and startup validate schema
version 1 and refuse unknown keys.

| Field | Rule |
| --- | --- |
| `schema` | `1` |
| `id` | kebab-case (`[a-z0-9]+(-[a-z0-9]+)*`) |
| `appId` | reverse-DNS, e.g. `io.github.vallewillian-source.popharness`; the Tauri identifier and the folder name for settings, webview data and the local server |
| `productName` | non-empty display name; window title and product name shown in the UI and desktop entry |
| `executableName` | `[a-z0-9-]+`; binary name, Wayland app id, `StartupWMClass`, `Icon` and desktop entry name `<executableName>.desktop` |
| `description` | package description and Linux comment |
| `linuxCategory` | freedesktop category (for example `Network` or `Utility`) |
| `server` | `{ "mode": "prompt" }`, `{ "mode": "prompt", "local": true }` or `{ "mode": "fixed", "url": "<http(s) origin>" }` |

`icons/` holds `icon.png` (1024×1024), `icon-512.png` (512×512), `icon.ico` (16–256 px),
`icon.icns` (16–1024 px) and optionally `icon.svg` and `tray.png`. The optional boolean `server.local`
is accepted only with `mode: "prompt"`; a fixed profile with `local: true` is refused. Verify a
profile with:

```bash
node desktop/scripts/product-check.mjs desktop/products/pop-harness
```

Committed profiles:

- `desktop/products/pop-harness/` — the POP Harness app in `prompt` mode with `server.local: true`.
- `desktop/products/test-fixed/` — a `fixed`-mode profile with placeholder URL `http://127.0.0.1:1`.
  It is never released; the smoke suite copies it to a temporary directory and substitutes the
  disposable server URL.

The final identity of the POP Harness app comes straight from `product.json`: product name
**POP Harness**, executable/icon/Wayland app id **`pop-harness`**, identifier
**`io.github.vallewillian-source.popharness`**, desktop entry **`pop-harness.desktop`**. There is no
name or path suffix.

### Server modes and local server

- **prompt** — first launch without a saved server shows the connect page, or the choice page when
  the profile has `server.local: true`. The connect input accepts `host`, `host:port` or an
  `http(s)://` origin; a bare loopback/private host defaults to `http`, any other host to `https`.
  Paths, queries, fragments and credentials are refused, and plain `http` to a non-loopback host
  shows a warning. Saving probes `GET <origin>/healthz` (200) and `GET <origin>/admin/v1/ui-config`
  (JSON with a string `product_name`), each with a 5 s timeout, writes the origin to
  `settings.json` and loads the Console. **Server → Change server…** reopens the choice page when
  the profile has `server.local: true` and the connect page otherwise, with the saved value;
  **Cancel** returns to the Console. **Server → Local server…** exists only for `server.local: true`
  profiles.
- **fixed** — the origin comes only from the profile's `server.url`. There is no connect page, no
  choice page, no Local server page, no **Server** menu and no `server.local` mode; environment and
  flag overrides are not accepted.
- **offline** — a main-frame load failure (or a failed start probe) shows the offline page with the
  address, **Try again** and, in prompt mode, **Change server**. When `serverKind` is `local`, the
  offline page also offers **Local server…**. While the page is visible the app retries
  automatically every 10 s.
- **starting** — the window opens on the local connect page while the startup probe runs.
  `desktop_get_server` waits for the shell to leave its starting state, so the connect page shows
  its loading state until the Console or the offline page loads; the connect-page load error appears
  only when the bridge is missing or the state read fails.

For a profile with `server.local: true`, the setup path runs without a terminal:

- **Choice page.** **Use this computer as the server** stores `serverKind: "local"`; if the local
  server is already configured it starts and opens the Console, otherwise the wizard runs. **Connect
  to an existing server** stops any active local server, clears the local kind and opens the connect
  page (prefilled when a saved remote server exists).
- **Setup wizard (`setup.html`).** Steps: **System check** (creates the server folders, prepares
  `secrets.bin`, runs the bundled `poph --version` and `poph doctor --json` when a configuration
  exists, checks free disk space where the platform reports it and a writable folder, selects a free
  loopback port); **Your organization** (name and Console language `en-US` or `pt-BR`); **AI model**
  (OpenAI-compatible provider address, model and API key with **Test connection** calling
  `GET {url_base}/models` with a 5 s timeout, or **Configure later**); **Knowledge search** (download
  the ~127 MB search model now or **Set up later**); **Installing** (ordered provisioning steps with
  retry, cancel and resume); **Done** (address, **Start POP Harness when I sign in** checked by
  default, and **Open Console**, which signs in through `consoleHost.localSession`).
- **Provisioning steps.** `check`, `config`, `migrate`, `model`, `token` and `organization`, run
  with a 120 s per-command timeout and a 30-minute model download timeout. Status, port, version,
  last error and completed steps are persisted in `<server folder>/state.json` after each step, so
  the wizard resumes after a cancel or crash. `config` renders `[server] address = "127.0.0.1"`,
  port, `[data]`, `[log]`, optional `[llm]` with `provider = "openai_compativel"`,
  `key_env = "POPH_DESKTOP_LLM_KEY"`, `[auth] mode = "token"`, `[ui] default_locale`,
  `[media] backend = "disk"` and the `[admin]` Argon2 token hash. Secrets are never written to
  `poph.toml`.
- **Supervisor.** Spawns `poph --config <poph.toml> serve --stop-on-stdin-eof` in the server folder
  with piped stdio and the allow-listed environment. Health requires `/healthz` (200) and
  `/admin/v1/ui-config` (200 JSON with `product_name`) within 25 s, polled every 150 ms with 1 s
  request timeouts. Unexpected exits restart with 1, 2, 5, 10 and 30 s backoff and stay `failed`
  (`crash_loop`) after 5 crashes in 5 minutes. Graceful stop closes stdin (10 s), sends `SIGINT` on
  POSIX (2 s), then kills; app quit bounds the stop to 12 s and leaves no orphan `poph`.
- **Local server page (`local-server.html`).** Polls state every second and shows status and
  address, **Start**, **Stop**, **Restart**, **Open data folder**, **Open logs folder**, the AI
  provider fields, **Start POP Harness when I sign in**, **Keep running when the window is closed**,
  a masked access token with **Show access token** / **Hide token** / **Copy token** (revealed only
  to the trusted local page, hidden again on blur) and **Use a remote server instead** with the
  **Stop the local server?** dialog.
- **Console sign-in.** When the local server is running and `serverKind` is `local`, the Console
  signs itself in through `consoleHost.localSession()` (see [Security model](#security-model)); an
  explicit **Sign out** sets the `poph-console.explicitSignOut` flag in `sessionStorage` and stops
  automatic sign-in in that tab.

Settings live in `<app settings folder>/settings.json`, written atomically with mode `0600` on POSIX.
`--pop-user-data=<dir>` overrides the app settings folder before setup; `--pop-server-data=<dir>`
overrides the server folder. The schema is version 2:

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
become empty settings.

## Install

Install the release for the host system. Choose **Use this computer as the server** on first launch
to run a local server, or **Connect to an existing server** to open a remote or shared server.

### Linux

Linux x64 ships as an `AppImage` only. Download
`POP-Harness-Desktop-<version>-linux-x86_64.AppImage`, make it executable and run it:

```bash
chmod +x POP-Harness-Desktop-<version>-linux-x86_64.AppImage
./POP-Harness-Desktop-<version>-linux-x86_64.AppImage
```

If the host lacks FUSE 2, run it with `APPIMAGE_EXTRACT_AND_RUN=1
./POP-Harness-Desktop-<version>-linux-x86_64.AppImage`, or extract it once with
`./POP-Harness-Desktop-<version>-linux-x86_64.AppImage --appimage-extract` and run
`./squashfs-root/AppRun`. Do not pass `--no-sandbox`.

To install an AppImage into the GNOME app grid for the current user, run the installer from the
repository:

```bash
bash desktop/scripts/install-appimage.sh ~/Downloads/POP-Harness-Desktop-<version>-linux-x86_64.AppImage
```

It copies the AppImage to `~/Applications/<executable>.AppImage`, writes
`$XDG_DATA_HOME/applications/<executable>.desktop` (default `~/.local/share/applications`), installs
the 256×256 and 512×512 hicolor icons under `$XDG_DATA_HOME/icons/hicolor/<size>/apps/<executable>.png`
and refreshes the desktop database and icon cache (falling back to touching the hicolor folder when
`gtk-update-icon-cache` is missing). For POP Harness the names are `pop-harness`, `POP Harness`,
`pop-harness.desktop` and `pop-harness.png`. Remove those exact files with:

```bash
bash desktop/scripts/install-appimage.sh ~/Applications/pop-harness.AppImage --uninstall
```

The AppImage is larger than the 0.3 build because it bundles WebKitGTK and the GStreamer media
plugins (about 219 MB vs about 156 MB for 0.3 on Linux).

### macOS

macOS arm64 (Apple silicon) ships as `POP-Harness-Desktop-<version>-macos-arm64.dmg` and
`POP-Harness-Desktop-<version>-macos-arm64.zip` (Intel Macs are not built). Open the `.dmg` (or
unzip the `.zip`), copy **POP Harness** to **Applications** and open it. The app is signed ad-hoc,
not notarized, so Gatekeeper blocks the first launch. Allow it in **System Settings → Privacy &
Security → Open Anyway**, or remove the quarantine flag from Terminal:

```bash
xattr -dr com.apple.quarantine "/Applications/POP Harness.app"
```

The app bundle carries the product `.icns` icon and `icons/icon.png`; its `Info.plist` has narrow
App Transport Security exceptions (`NSAllowsArbitraryLoadsInWebContent` and
`NSAllowsLocalNetworking`) so the webview can load plain `http://` servers, including local and LAN
addresses, while native loads keep ATS defaults. Verify the ad-hoc signature with
`codesign --verify --deep --strict "/Applications/POP Harness.app"`.

### Windows

Windows x64 ships as `POP-Harness-Desktop-<version>-windows-x64-setup.exe`. Run it; the NSIS
installer is per-user (`installMode: currentUser`), asks for an installation folder and needs no
administrator rights. If WebView2 is missing, the bootstrapper downloads it during setup (this needs
internet access). The installer and app are not code-signed yet: if SmartScreen shows "Windows
protected your PC", choose **More info → Run anyway**. The Start-menu shortcut carries the
application id used for Windows toast notifications. The installed files include `pop-harness.exe`,
`product.json`, `icons/icon.png`, `icons/tray.png`, `server/poph.exe`,
`server/poph-extractor.exe` and `uninstall.exe`; the installer also carries the profile `.ico`.
Uninstall **POP Harness** from **Settings → Apps**.

### Verify a release download

Release files are GPG-signed by a dedicated key; the public key is
[`keys/pop-harness-release-signing.asc`](../../keys/pop-harness-release-signing.asc) (fingerprint
`3D7AFBF698C4756187B1607B18EC990C79A08AFB`, expires 2029-12-20). The signatures artifact
`POP-Harness-Desktop-<version>-signatures` holds a combined `SHA256SUMS`, its `SHA256SUMS.asc` and
one detached `.asc` per release file. With the four release files and those signature files in one
folder:

```bash
gpg --import keys/pop-harness-release-signing.asc
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum -c SHA256SUMS
gpg --verify POP-Harness-Desktop-<version>-linux-x86_64.AppImage.asc POP-Harness-Desktop-<version>-linux-x86_64.AppImage
```

`gpg --verify` prints `Good signature` and `sha256sum -c` reports `OK` for every file in
`SHA256SUMS`. Replace the last line's file with the asset downloaded for the host (`.dmg`, `.zip`
or setup `.exe`); each asset has its own `.asc`. Details are under [Release signing](#release-signing).

## Data folders

All folders follow the profile identifier (`appId`): for POP Harness,
`io.github.vallewillian-source.popharness`. `<id>` below means that identifier. The folders are
separate from the 0.3 app; no settings, cookie or local-server data is shared with or migrated from
0.3.

| What | Linux | macOS | Windows |
| --- | --- | --- | --- |
| App settings (`settings.json`, `instance.lock`, `instance.sock`/`instance.port`) | `$XDG_CONFIG_HOME/<id>/`, default `~/.config/<id>/` | `~/Library/Application Support/<id>/` | `%APPDATA%\<id>\` |
| Webview cookies and storage | `$XDG_DATA_HOME/<id>/`, default `~/.local/share/<id>/` | app data folder for `<id>` | app data folder for `<id>` |
| Local server folder | `$XDG_DATA_HOME/<id>/server`, default `~/.local/share/<id>/server` | `~/Library/Application Support/<id>/server` | `%LOCALAPPDATA%\<id>\server` |
| Autostart | `$XDG_CONFIG_HOME/autostart/pop-harness.desktop` | `~/Library/LaunchAgents/<id>.plist` | `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value `POP Harness` |
| Downloads | `$XDG_DOWNLOAD_DIR`, else `XDG_DOWNLOAD_DIR` in `$XDG_CONFIG_HOME/user-dirs.dirs`, else `~/Downloads` | `~/Downloads` (or the system Downloads folder) | the system Downloads folder (`FOLDERID_Downloads`) |

Overrides and flags used by the shell:

| Flag / variable | Effect |
| --- | --- |
| `--pop-product <dir>` | Product profile directory when running from source (presence marks the build as unpackaged); packaged builds read the bundled `product.json` and refuse to need it. |
| `--pop-user-data[=<dir>]` | Override the app settings folder; webview data moves to `<dir>/webview`. |
| `--pop-server-data <dir>` | Override the local server folder. |
| `--url <url>` | Development flag: open the given URL directly and scope the bridge and runtime capability to its origin. |
| `--background` | Start hidden (used by the login entry). |
| `--pop-smoke-notifier` | Allow the fake notifier in a packaged-style launch when `POPH_SMOKE_FAKE_NOTIFIER_LOG` is set. |
| `POPH_SMOKE_FAKE_NOTIFIER_LOG` | Absolute path of the fake notifier JSON-lines sink (debug/unpacked builds, or with the flag above). |
| `POPH_BINARY`, `POPH_SERVER_BIN_DIR`, `POPH_EXTRACTOR_BINARY` | Resolve `poph` and `poph-extractor` for unpacked/local-server runs; packaged builds use the bundled `resources/server/`. |
| `POPH_DESKTOP_LLM_KEY` | Default environment variable name that carries the model API key to the child `poph`; the value lives in `secrets.bin`, not in `poph.toml`. |

Inside the server folder:

| Item | Content |
| --- | --- |
| `poph.toml` | Server configuration: `127.0.0.1`, chosen port, `data` folder, provider URL and model (no API key), `[auth] mode = "token"`, disk media, Console language and the hash-only global token entry. Mode `0600`. |
| `secrets.bin` | Schema-1 JSON envelope `{ schema, backend, payload }`. With backend `secret_service` (keyring service `pop-harness`: Secret Service on Linux, Keychain on macOS, Credential Manager on Windows) a random key in the OS keyring encrypts the record with AES-256-GCM. When the keyring is unavailable the file is `file_0600` (base64 plain text, owner-only `0600`) and the setup reports `fallback_notice`. It holds `POPH_CIPHER_KEY`, the model API key and the local admin token. |
| `state.json` | Server status, port, version, last error and completed setup steps. Mode `0600`. |
| `data/` | `harness.db`, `rag.db`, `blobs/`, `models/` and `avatars/`. |
| `logs/poph.log` | Server output with secrets redacted, rotated at 10 MiB into `poph.log`, `poph.log.1` and `poph.log.2`. |

The Local server page has **Open data folder** and **Open logs folder**. The system prerequisites
are at least 1 GB free in the server folder; the optional search model adds about 127 MB.

## Upgrade from 0.3

Uninstall 0.3 before installing 0.4. On Windows the old and new apps share the name and Start-menu
shortcut; side-by-side installation is not supported. Quit 0.3 first so its local server stops.

- **Local-server data from 0.3 is not migrated.** 0.4 uses the identifier folders above and does
  not read the 0.3 folders. 0.3 stored local secrets with its own OS encryption (`backend:
  "safe_storage"`); 0.4 refuses such a file with `legacy_safe_storage` and leaves it byte-identical.
  Do not copy `secrets.bin`. Start a new local setup in 0.4; if you want data from 0.3, export a
  backup from 0.3 before uninstalling (see [Back up and restore in the install
  guide](../getting-started/desktop.md#back-up-and-restore)) and keep the old folder.
- **Where 0.3 leaves its data.** It stays untouched where 0.3 wrote it:
  - Linux: settings in `~/.config/POP Harness/` (or `$XDG_CONFIG_HOME/POP Harness/`), local server in
    `~/.local/share/pop-harness/server` (or `$XDG_DATA_HOME/pop-harness/server`), autostart in
    `~/.config/autostart/pop-harness.desktop`.
  - macOS: `~/Library/Application Support/POP Harness/` (settings and `server/`).
  - Windows: settings in `%APPDATA%\POP Harness\`, local server in `%LOCALAPPDATA%\POP Harness\server`.
  - Any earlier Tauri-suffixed test build also left its own folders (`~/.config/<id>.tauri/`,
    `~/.local/share/pop-harness-tauri/server`, `~/Library/Application Support/<id>.tauri/`); they are
    separate too and can be removed once no longer needed.
- **Remote-server users reconnect once.** The saved remote address, session cookies and window
  session storage from 0.3 are not carried over. In 0.4 choose **Connect to an existing server**,
  enter the address and sign in with the access token (or account) again. A token login on a remote
  server lives in the Console's `sessionStorage` per window, so it is entered again after the app
  quits or its window is recreated; account sessions persist through the `pop_auth_refresh` cookie
  in the 0.4 webview folder.
- 0.3 remains available for users who need to stay on the old local server. Uninstalling 0.3 removes
  the old app files; the data folders above remain until deleted manually.

## Build and test

### Prerequisites

- Node.js ≥ 22.18, pnpm 12 and Rust 1.100.0 (the toolchain pinned by `rust-toolchain.toml`).
- Tauri 2 build dependencies for the host: on Linux the WebKitGTK 4.1, GTK 3, librsvg, libsoup 3,
  libayatana-appindicator and patchelf development packages, `squashfs-tools`, `libfuse2`, `file`,
  `xvfb` and the GStreamer base/good plugins; on macOS Xcode command-line tools; on Windows the
  Rust toolchain, WebView2 and NSIS (installed by Tauri's bundler). The Linux CI step installs
  `libwebkit2gtk-4.1-dev libgtk-3-dev librsvg2-dev patchelf libayatana-appindicator3-dev
  libsoup-3.0-dev libjavascriptcoregtk-4.1-dev squashfs-tools libfuse2 file xvfb
  gstreamer1.0-plugins-base gstreamer1.0-plugins-good`.
- `pnpm --dir desktop install --frozen-lockfile` installs the pinned Tauri CLI 2.13.1, Vite,
  TypeScript, Vitest and esbuild.

### Build an artifact

`desktop/scripts/build.sh` detects the host platform and builds only for it; packaging never
cross-builds (`--target` is refused when it differs from the host, exit 3). The version comes from
`desktop/package.json`.

```bash
bash desktop/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir with poph and poph-extractor> --output <fresh dir>
bash desktop/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir> --dir --output <fresh dir>
```

Flags:

- `--product <dir>` (required) — profile directory with `product.json` and `icons/`; validated by
  `desktop/scripts/product-check.mjs`.
- `--output <dir>` (required) — receives the artifact; nothing is installed or published.
- `--server-bin <dir>` — required when `server.local = true` and refused for profiles without it
  (`test-fixed`, for example). The directory must contain `poph` and `poph-extractor` (with `.exe`
  on Windows). `desktop/scripts/server-bin-check.mjs` verifies each binary against the host
  platform (ELF x86-64 on Linux, Mach-O arm64 on macOS, PE32+ x64 on Windows), prints its size and
  sha256, and bundles both under `resources/server/` (on Linux inside the AppImage and unpacked
  output).
- `--target <linux|mac|win>` — optional platform check; refused when it is not the host.
- `--dir` — build an unpacked binary (`tauri build --no-bundle`) instead of a bundle: `<output>/pop-harness`
  (`pop-harness.exe` on Windows) plus `resources/` with `product.json`, `icons/icon.png`, optional
  `icons/tray.png`/`tray.png`, and `server/poph` + `server/poph-extractor`.
- `--fix-bundled-libs` — pass `--remove-bundled-libs` to `desktop/scripts/fix-appimage.sh` (Linux
  only). The default keeps the bundled libraries and only reports them.
- `-h`, `--help` — usage.

What the script does: reads the version from `desktop/package.json`; validates the profile; builds
the renderer pages with Vite into a staging directory; rebuilds the bridge bundle
(`desktop/web/scripts/build.mjs`); generates the Tauri configuration with
`desktop/scripts/tauri-config.mjs`; runs `tauri build` with `CARGO_TARGET_DIR` (default
`desktop/target`), debug info off (`CARGO_PROFILE_*_DEBUG=0`), `NO_STRIP=1` and
`APPIMAGE_EXTRACT_AND_RUN=1` on Linux. On `/usr/lib64` GStreamer layouts it exports
`GSTREAMER_PLUGINS_DIR` and `GSTREAMER_HELPERS_DIR` so the media framework plugin is found. It
verifies the output and prints size and sha256.

Per-platform outputs (the same script on each host):

| Host | Output | Notes |
| --- | --- | --- |
| Linux | `<output>/pop-harness-<version>-x86_64.AppImage` | AppImage with `bundleMediaFramework: true`. The embedded desktop entry carries `Name=POP Harness`, `Icon=pop-harness` and `StartupWMClass=pop-harness`; `icons/icon.png` and the server binaries are bundled. Rename it to `POP-Harness-Desktop-<version>-linux-x86_64.AppImage` when publishing. |
| macOS | `<output>/POP Harness.app`, `pop-harness-<version>-macos-arm64.dmg`, `pop-harness-<version>-macos-arm64.zip` | arm64 only; ad-hoc signed (`signingIdentity: "-"`, `hardenedRuntime: false`) with the profile `.icns` icon and `icons/icon.png`; the zip is made with `ditto`. |
| Windows | `<output>/pop-harness-<version>-x64-setup.exe` | NSIS per-user (`installMode: currentUser`), WebView2 `downloadBootstrapper`, profile `.ico` icon and `icons/icon.png`/`icons/tray.png` resources; server binaries carry the `.exe` suffix. |

The Linux AppImage bundles GStreamer plugins because audio playback needs `appsink` and
`autoaudiosink`; `desktop/scripts/fix-appimage.sh` reports the six bundled Wayland/xcb libraries
(`libwayland-cursor.so.0`, `libwayland-egl.so.1`, `libwayland-server.so.0`, `libxkbcommon.so.0`,
`libxcb-render.so.0`, `libxcb-shm.so.0`) and removes them from `usr/lib/` only with
`--remove-bundled-libs`, which repacks an AppImage and needs `appimagetool` in `PATH`.

### Running from source

Build the renderer pages into `desktop/app/ui`, build the app crate and run it with a temporary
profile:

```bash
pnpm --dir desktop exec vite build --config desktop/vite.renderer.config.ts --outDir desktop/app/ui
cargo build --manifest-path desktop/Cargo.toml -p poph-desktop-tauri-app --locked
desktop/target/debug/pop-harness --pop-product desktop/products/pop-harness \
  --pop-user-data <temp dir> --pop-server-data <temp dir>
```

For local-server runs from source, point `POPH_SERVER_BIN_DIR` or `POPH_BINARY` at a build of
`poph` and `poph-extractor` (or set `POPH_EXTRACTOR_BINARY`). `--url <url>` opens one URL directly.
A packaged build is identified by the absence of `--pop-product` and reads the bundled resources.

### Tests and CI

```bash
bash desktop/scripts/typecheck.sh   # TypeScript + bridge bundle freshness
bash desktop/scripts/test.sh        # script tests, renderer Vitest, core cargo tests, web Vitest
```

The desktop script tests run with `node --test scripts/tests/*.test.mjs` inside
`desktop/scripts/test.sh`. The renderer and core tests cover the local-server logic, settings
migration, sockets, notifications, guards and OS integration. CI jobs in
`.github/workflows/ci.yml`:

- `Desktop` — type check and unit tests on `ubuntu-24.04` when `desktop/**` changes.
- `desktop-portability` — on `macos-15` and `windows-2022` for desktop changes: core clippy, core
  tests, the OS integration proof (`--test os_integration --test background`) and
  `cargo check -p poph-desktop-tauri-app`.
- `cargo fmt --manifest-path desktop/Cargo.toml --all -- --check` runs in the desktop job; workspace
  clippy and nextest cover the rest of the repository.

The local PR gate is `bash scripts/ci-fast.sh`; it runs the desktop type check and tests when
`desktop/**` changes.

### Smoke suite

The local end-to-end suite is `desktop/scripts/smoke.sh`; it is not part of CI and runs on Linux
with `WebKitWebDriver` (`webkit2gtk4.1-webdriver`) and `tauri-driver` 2.2.0 (installed into the
cache when missing), under `xvfb-run` with `GDK_BACKEND=x11` when available:

```bash
bash desktop/scripts/smoke.sh --poph <poph-binary> [--server-bin <dir>] [--app <unpacked dir>] [--out <dir>] [--only <ids>] [--keep]
```

Without `--app` the script builds an unpacked app with `build.sh --dir`. `--poph` points at a
disposable token-mode `poph` binary whose directory also supplies `poph-extractor` unless
`--server-bin` is given. The suite uses a fresh temporary root with its own `poph.toml`, data
folder, isolated `HOME`, disposable keys and global token on a free loopback port; a fake
OpenAI-compatible LLM stub, a fake opener (`desktop/smoke/fake-opener.sh`) and the fake notifier
(`POPH_SMOKE_FAKE_NOTIFIER_LOG`) ensure no real browser or notification is touched. Outputs under
`--out` include `results.json`, Dark/Light screenshots, `opener.log`, `notifier.log`, `build.log`
and the disposable server logs. It refuses output and temporary paths under
`~/.cache/poph-local-stack` and `~/.config/poph-local-stack`; the `poph` binary itself may be
executed read-only from anywhere.

Specs TSK-01 through TSK-19 cover: first run, refusals, token login, relaunch, Change server,
offline recovery, window.open, navigation, isolation, sandbox, fixed mode (`test-fixed`), token
session, notifications, choice page, local setup with the fake LLM stub, relaunch/quit, local/remote
switch, setup failure and schema-1 settings migration. `--only <ids>` runs a diagnostic partial
set. On success the temporary root is removed; on failure it is kept and its path is printed.

## Release signing

Every published version is one signed GitHub Release built and published by
`.github/workflows/release.yml`. The workflow runs on a push to `release/<version>` or
`hotfix/*` (preparation) and on a push to the version tag `v<version>` (publication):

- **Preparation** builds the server image for `linux/amd64` and `linux/arm64` (pushed with the
  version and architecture tags; `stable` and `latest` stay untouched), the Linux packages and the
  three desktop applications, signs every asset, and creates or updates a **draft** GitHub Release
  `v<version>` with the notes extracted from the `CHANGELOG.md` section of that version. Nothing is
  public and the `stable` branch and tags do not move.
- **Publication** on the tag `v<version>` verifies the prepared draft assets and signatures (or
  builds the three sets when no draft exists), publishes the GitHub Release, moves the image
  `stable` and `latest` tags to the version manifest digest, and fast-forwards the repository
  `stable` branch to the tagged commit. A failure of any set fails the workflow and leaves the
  release unpublished.
- **Image visibility** is a separate explicit step, never an effect of a branch or `main` push. On
  the version tag, dispatch the `Server image` workflow with `publish=true`, `mode=promote` and
  `make_public=true`; it retags `stable` and `latest` to the same digest and asks GitHub to set the
  GHCR package visibility to public. If the token cannot change it, the workflow prints the package
  settings link so the owner can set it manually.

The release assets have stable names:

- `pop-harness-server-<version>-linux-x64.tar.gz`
- `pop-harness-server-<version>-linux-arm64.tar.gz`
- `POP-Harness-Desktop-<version>-linux-x86_64.AppImage`
- `POP-Harness-Desktop-<version>-macos-arm64.dmg`
- `POP-Harness-Desktop-<version>-macos-arm64.zip`
- `POP-Harness-Desktop-<version>-windows-x64-setup.exe`
- `pop-harness-server-image-<version>.json` (image repository, version, revision, manifest digest and
  per-platform digests)
- `SHA256SUMS`, `SHA256SUMS.asc` and one detached `.asc` per asset, all armoured GPG signatures.

The public key is committed at
[`keys/pop-harness-release-signing.asc`](../../keys/pop-harness-release-signing.asc):

- Fingerprint: `3D7AFBF698C4756187B1607B18EC990C79A08AFB` (key id `18EC990C79A08AFB`)
- UID: `POP Harness Release Signing <vallewillian-source@users.noreply.github.com>`
- Created 2026-12-21, expires 2029-12-20

The private key and its passphrase never live in the repository. They are GitHub repository secrets
(`GPG_SIGNING_PRIVATE_KEY` and `GPG_SIGNING_PASSPHRASE`) consumed only by the workflow. The release
job imports the private key into a temporary `GNUPGHOME`, confirms the imported fingerprint equals
the one above, writes one combined `SHA256SUMS` covering every asset in the repository format
(`<sha256>  <filename>`, two spaces, sorted by filename), signs `SHA256SUMS` and each asset with
armored detached signatures, verifies every signature with the public key and checks `SHA256SUMS`
before uploading anything. The same key and scheme sign the standalone
`.github/workflows/desktop-release.yml` run, which still uploads its own
`POP-Harness-Desktop-<version>-signatures` artifact when dispatched directly; the unified release
calls that workflow only for the platform builds.

To verify a downloaded release, use the commands under [Verify a release download](#verify-a-release-download).
A good verification prints `Good signature from "POP Harness Release Signing ..."`. `sha256sum -c`
checks every listed file present in the folder; use `sha256sum --ignore-missing -c SHA256SUMS` to
check only the assets you downloaded. Replace the key before 2029-12-20 by generating a new dedicated
key, publishing its public key in `keys/pop-harness-release-signing.asc`, updating the fingerprint
asserted by the release and desktop sign jobs and recorded here, and replacing the
`GPG_SIGNING_PRIVATE_KEY` and `GPG_SIGNING_PASSPHRASE` repository secrets.

### Release workflow

`.github/workflows/desktop-release.yml` is manual (`workflow_dispatch` with a `version` input that
must equal `desktop/package.json`'s version; an empty input uses the package version). It has
`permissions: contents: read` and publishes nothing. Jobs:

1. `release` matrix — `ubuntu-22.04` (`linux-x86_64`), `macos-15` (`macos-arm64`) and
   `windows-2022` (`windows-x64`). Each job installs the pinned toolchain, Node 22.18 and pnpm, builds
   the release server binaries (`cargo build --release --locked -p poph -p poph-files --bins`), lays
   them out in `server-bin/` (`.exe` on Windows), runs `pnpm --dir desktop install --frozen-lockfile`
   and `bash desktop/scripts/build.sh --product desktop/products/pop-harness --server-bin <dir>
   --output desktop-output`, collects the platform artifacts with
   `scripts/release/collect-desktop-artifacts.mjs` (renaming them to the four
   `POP-Harness-Desktop-<version>-…` names, plus `SHA256SUMS` and `SIZES.txt`) and uploads
   `POP-Harness-Desktop-<version>-<target>` with 14-day retention. On macOS it also inspects the
   bundle and `Info.plist` with `plutil` and `codesign`.
2. `sign` — on `ubuntu-22.04`, imports the GPG key, collects the four files, writes and signs
   `SHA256SUMS` and each asset, verifies the signatures, uploads
   `POP-Harness-Desktop-<version>-signatures` (14-day retention) and writes the fingerprint and file
   list to the step summary. When the workflow is called by `.github/workflows/release.yml`, the
   unified release job performs the single combined signing instead.

The version source is `desktop/package.json`; the Cargo workspace and Tauri configuration carry the
same version. Unified publication is described under [Release signing](#release-signing).

`.github/workflows/server-portability.yml` is separate from the desktop release and from
`CI result`: on dispatch, weekly, and pull requests touching `crates/poph-files/**`,
`crates/poph/src/server.rs`, `scripts/server-smoke.mjs` or the workflow, it checks the model download
on `ubuntu-22.04` and runs `scripts/server-smoke.mjs --extractor-check --skip-model` on
`ubuntu-22.04`, `macos-15` and `windows-2022`, uploading `poph`, `poph-extractor`, `results.json`
and `SHA256SUMS` per target.

## Security model

- **One webview, no Node runtime.** The Console is loaded top-level from its own server origin, so
  login, cookies, SSE, modules and access rules are those of the server. Local pages are served by
  the app at the local origin; `withGlobalTauri` is `false` and there is no Node integration and no
  Tauri shell plugin. On Windows release builds use the `windows` subsystem so no console window
  appears.
- **CSP.** Local pages use
  `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost`
  (`desktop/app/tauri.conf.json`). The `ipc:` and `http://ipc.localhost` sources are added to the
  local policy because local pages call Tauri commands; the local pages make no other network
  request. The remote Console keeps its own server CSP; under `connect-src 'self'`, `invoke` calls
  travel through Tauri's `postMessage` fallback and still return objects.
- **Bridge origin isolation.** The document-start initialization script defines
  `window.desktop` (the 20 methods from `desktop/src/shared/bridge.ts`) only on the local origin,
  `window.consoleHost` (frozen, `version: 2`, `isSupported`, `notify`, `localSession` and
  `onActivate`) only on the configured server origin, and nothing on any other origin. The origin is
  not in the committed bundle; it is injected per navigation. The script is installed for the top
  frame only and is passed when the window is created on every platform, so the first local page
  already has `window.desktop`. On macOS and Windows the main window is recreated when the server
  origin changes; on Linux the WebKitGTK `UserScript` is replaced at runtime. Event listening for
  `onActivate` uses Tauri's event plugin (`plugin:event|listen`/`unlisten`).
- **ACL, two layers.** Local commands are granted by the static capability
  `desktop/app/capabilities/local.json` to window and webview `main` on local content only. Remote
  commands are granted by a runtime capability created per configured server and login origin
  (`remote-console-<sanitized-origin>`), with only the console-host commands and event listen/unlisten
  permissions; old capabilities grant nothing from a different webview origin because every command
  re-checks the current URL. The `allow-smoke-notify-click` permission is added only when the fake
  notifier is active.
- **Rust origin re-check on every command.** `desktop_*` commands accept only a webview whose
  current URL origin is the local origin and whose path is one of `/connect.html`, `/offline.html`,
  `/setup.html`, `/local-server.html`, rejecting backslashes and encoded dot/slash sequences.
  `console_host_*` commands accept only a webview whose current URL origin equals the configured
  server origin. `localSession` additionally requires the managed local origin, `serverKind =
  local`, a token in `secrets.bin`, and grants at most one token per second. A refusal returns
  `Untrusted IPC sender`.
- **Navigation and window opening.** The ported `decide_navigation` allows only the app origin
  while local content is shown and the configured server/login origin on remote content, refuses
  credentials in URLs, passes foreign `http(s)`, `mailto:` and `tel:` main-frame targets to the OS
  opener (deduped for 250 ms) and denies them in-app; other schemes such as `file:` are denied.
  `decide_window_open` sends external `http(s)`, `mailto:` and `tel:` to the opener, allows a
  same-origin `blob:` only from a same-origin opener in a child `WebviewWindow` labelled `window-N`
  with the same navigation guard and no bridge, and denies everything else.
- **Permissions.** Requests are granted only for the configured server origin and only for
  `notifications`, `clipboard-read` and `fullscreen` (`clipboard-sanitized-write` is also listed in
  the core allowlist); media, geolocation, pointer lock, device info, media keys, website data
  access, missing-media-plugin installation and all other requests are denied. On Linux this uses
  WebKitGTK's `permission-request` handler, which also disables JavaScript clipboard access on
  local pages. On macOS and Windows the Tauri `on_permission_request` handler applies the same
  allowlist; Windows clipboard-read goes through the WebView2 permission handler, and macOS keeps
  WKWebView's default clipboard access. The user agent of every page appends
  ` PopHarnessDesktop/<version> (<profile id>)`.
- **IPC payloads.** The 20 `desktop_*` handlers validate their arguments with the same limits as the
  original contracts: server origin canonicalization, cancel actions `back` and `change_server`,
  choice `local` and `remote`, provisioning step ids, folder kinds `data` and `logs`, strict
  local-settings shapes, and provider URL (≤ 2048), model (≤ 256), API key (≤ 8192), locale (≤ 16)
  and organization/department name (≤ 200) lengths.
- **Local-server secrets.** `<server folder>/secrets.bin` is a schema-1 JSON envelope
  `{schema, backend, payload}`. With `secret_service`, a random key in the OS keyring (service
  `pop-harness`, account `secrets-key`) encrypts the JSON record with AES-256-GCM. When the keyring
  is unavailable the backend is `file_0600`: base64 plain text, owner-only `0600`, in a `0700`
  folder, reported as `fallback_notice`. The file is written atomically through a temporary file with
  fsync and rename and holds the cipher key (`POPH_CIPHER_KEY`, 32 random bytes base64, generated
  once), the model API key and the local admin token. Secrets never appear in `poph.toml`,
  `state.json`, `settings.json`, logs, child arguments or the Console; the only paths that return the
  admin token are **Reveal token** on the trusted local page and the origin-bound `localSession`
  bridge.
- **Token hash only in `poph.toml`.** The `[admin]` entry stores the Argon2 hash from
  `poph token global` labelled `desktop`; `poph.toml`, `state.json` and `settings.json` are written
  atomically with mode `0600`.
- **Child environment allow-list.** The child gets only `PATH`, `HOME`, `TMPDIR`, `TMP`, `TEMP`,
  `LANG` and `LC_ALL` on POSIX (`USERPROFILE`, `LOCALAPPDATA`, `APPDATA`, `SystemRoot`, `windir` and
  `PATHEXT` are added on Windows), plus `POPH_CIPHER_KEY` and the LLM key (default variable name
  `POPH_DESKTOP_LLM_KEY`; the name is validated and cannot collide with the allow-list or the
  cipher key). It never inherits the rest of the parent environment.
- **Loopback only.** `poph.toml` always renders `[server] address = "127.0.0.1"`; port selection
  prefers the configured port, then 7480 and 7481–7499, skipping reserved development-stack ports
  (5232, 5432, 6379, 8045, 8081, 8098, 8110, 9000, 9001, 18491, 18493, 18495, 18496, 18795, 18796,
  18797). The local server has no TLS, LAN bind or Internet exposure.
- **Logs and errors.** Captured `poph` logs replace the current secret values and redact JSON secret
  fields, `key=value` entries, authorization headers, bearer/basic tokens, JWTs and private keys
  before writing. Rotation keeps 3 files of 10 MiB, with 40 recent redacted lines exposed to the
  Local server page. Provisioning output is redacted the same way before it reaches the page.
- **Notifications.** `consoleHost.notify` validates title (≤ 120 characters), body (≤ 240), tag
  (`^[A-Za-z0-9:_-]{1,64}$`) and a same-origin path URL of at most 2048 characters (single leading
  `/`; `//host`, absolute URLs and other schemes refused), allows 10 per 10 s per sender, refuses
  payload icons and uses only the bundled `icons/icon.png` when present (≤ 2 MiB), keeps at most 16
  live notifications (LRU) and replaces a live notification with the same tag. A click revalidates
  that the server origin is unchanged and the webview is still on it before presenting the window
  and emitting `console-host-activate` to that webview; stale clicks are discarded.
- **Accepted gaps.** See [Known gaps and limitations](#known-gaps-and-limitations) for Linux cookie
  and sandbox behaviour, unsigned apps and platform-specific limits.

## Sessions and notifications

- **Sessions follow the webview, with automatic local sign-in.** Account sessions (servers
  configured for account login) persist across relaunch through the `pop_auth_refresh` cookie.
  Token logins on remote servers are kept in the Console's `sessionStorage` (per window), so they
  are gone after the app quits or its window is recreated. For the app-managed local server, the
  Console obtains the token from `window.consoleHost.localSession()` on the login screen and signs
  in automatically, except in a tab where the user signed out (`poph-console.explicitSignOut`).
- **Change server in a token-login Console.** Choosing **Change server…** closes the Console view.
  **Cancel** returns to the Console in a fresh view, so a remote token session is no longer there
  and the token must be entered again; account sessions still persist through the refresh cookie. A
  local server Console signs itself in again through `localSession`.
- **Desktop notifications.** The desktop app uses the narrow `consoleHost` bridge instead of Web
  Push. `notify({title, body, tag, url, silent})` validates its input as described in the
  [Security model](#security-model), shows a native notification through the platform backend and
  binds it to the originating server origin and top frame. A click presents and focuses the window,
  then sends the same-origin conversation path to the Console through `consoleHost.onActivate`,
  which routes in-app. Stale notifications are discarded when the server origin changes or the
  webview is destroyed. Notification titles and bodies are built in the Console locale; the payload
  carries only the department and the channel, never the customer name or message text.
- **Platform backends.** Linux uses the freedesktop D-Bus notification service (`notify-rust`),
  macOS uses Notification Center and Windows uses Windows toast notifications. Linux needs a session
  bus and the notification service; macOS needs a signed app bundle and user approval for
  Notification Center (an unsigned/ad-hoc bundle can fail to register); Windows matches toasts to
  the app id carried by the Start-menu shortcut (`appId`). On Windows the `silent` flag is not
  enforced by the toast backend. The notification click is handled by the app run loop; on macOS the
  activation uses the legacy Notification Center click path.
- **Retention.** At most 16 live notifications are retained (LRU); eviction, replacement, close,
  failure and webview destruction release stale entries so late callbacks cannot activate a newer
  notification.
- **Downloads.** A download is saved into the platform Downloads folder under a unique name
  (`name (1).ext`, …) that never overwrites an existing file. On success a native **Saved <file>**
  notification is shown; activating it opens the folder with the OS opener. When notifications are
  unavailable the download still succeeds and the notice is silent. There is no interactive save
  dialog in this release.
- **Smoke fake notifier.** The local smoke suite can set `POPH_SMOKE_FAKE_NOTIFIER_LOG` and
  `--pop-smoke-notifier` to use a JSON-lines fake notification backend; a packaged build ignores the
  environment variable unless the explicit flag is passed.

The browser and platform notification matrix and manual test steps are in
[Console notifications](notifications.md); the Console dialog and capability states are in the
[Console reference](../reference/console.md#pwa-web-push-and-notifications).

## Known gaps and limitations

- **Linux cookies are unencrypted.** WebKitGTK stores cookies in the webview data folder without OS
  cookie encryption. Folders the app creates are `0700` and config, state and secret files are
  `0600`; files WebKitGTK creates keep WebKitGTK's own modes. Hardening is planned for a later
  phase.
- **No web-process sandbox by default on Linux.** WebKitGTK launches `WebKitWebProcess` and
  `WebKitNetworkProcess` without a sandbox unless `WEBKIT_FORCE_SANDBOX=1` is set in the environment
  before the first web process, when WebKitGTK spawns `bwrap` and `xdg-dbus-proxy`. The app does not
  set either `WEBKIT_FORCE_SANDBOX` or `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS` (Rust 2024 forbids
  `set_var` under the workspace's `unsafe_code = "forbid"`); set `WEBKIT_FORCE_SANDBOX=1` in the
  launcher environment when wanted. There is no fuses equivalent and no ASAR.
- **macOS and Windows are verified only on GitHub runners.** The build, bridge isolation, cookie
  persistence and OS integration are proven by automated jobs on `macos-15` and `windows-2022`; no
  one has tested the installer or the apps by hand on a Mac or Windows machine. Not hand-verified:
  the Notification Center permission prompt and click on an unsigned/ad-hoc bundle, the legacy
  macOS click path, actual launch at next login from the LaunchAgent, Dock/menu/tray visuals,
  second-launch window focus, Windows toast AUMID matching and foreground focus rules, the
  `silent` flag on Windows toast, the next-login effect of the `HKCU\...\Run` entry, and
  interactive openers/downloads.
- **Unsigned and ad-hoc builds.** macOS builds are ad-hoc signed, not notarized, so Gatekeeper
  warns on first launch; Windows builds are unsigned, so SmartScreen warns. macOS notifications
  require a signed bundle and user approval; Windows toasts may need the Start-menu shortcut's app
  id. Paid certificates, notarization and auto-update are not included.
- **Single instance transport.** Linux uses a Unix socket (`instance.lock` + `instance.sock`).
  macOS and Windows use a per-user file lock plus a loopback TCP port file (`instance.lock` +
  `instance.port`) because the macOS Unix socket path limit is 104 bytes. The window focus on a
  second launch is automated-tested but not hand-verified, and Windows foreground-lock rules can
  block focus stealing from a background app.
- **Openers run without a shell.** Links and folders open through `xdg-open` on Linux,
  `/usr/bin/open` on macOS and `explorer.exe <target>` on Windows; shell programs are refused.
- **Start at login.** Linux writes the XDG autostart entry; macOS writes a LaunchAgent plist (the
  toggle writes or removes the file; actual `launchctl` bootstrap at next login is not
  hand-verified); Windows writes the `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value
  (Task Manager approval and launch at next login are not hand-verified).
- **Windows installer setup icon.** The `.app`, installed binary and resources carry the product
  icon, but the NSIS setup executable's own PE icon resource was not inspected in the packaging
  proof; the setup file may show a generic icon.
- **Larger Linux AppImage.** The AppImage bundles WebKitGTK and the GStreamer media plugins needed
  for audio; the measured build is about 219 MB versus about 156 MB for 0.3. `rpm`, `deb` and
  Flatpak packages are not built; Linux arm64 is not built.
- **No auto-update, Intel Mac or ARM Windows.** Updating is a manual download (and manual uninstall
  of 0.3 first). macOS is arm64 only, Windows is x64 only and Linux is x64 only.
- **Local-server scope.** The local server is loopback only, runs while the app runs, has no OS
  service, LAN/TLS, backup UI, multiple local servers, or email/password accounts; its auth is
  token mode. WhatsApp/EvolutionAPI, Matrix, Jev, flows and calendar services are not available on
  the local server in this release.
- **0.3 data is not migrated.** Local-server settings, secrets and data from 0.3 remain in the old
  folders; v0.3 `safe_storage` secrets are refused. See [Upgrade from 0.3](#upgrade-from-03).
- **No interactive save dialog.** Downloads save directly to the Downloads folder with a saved-file
  notification; a GTK/macOS/Windows save dialog is deferred.
- **No interactive UI automation on macOS and Windows.** Linux smoke uses WebDriver under Xvfb;
  macOS and Windows rely on automated runner checks and manual acceptance.

## Troubleshooting

- **Blank window in the AppImage** — first try `WEBKIT_DISABLE_DMABUF_RENDERER=1`. If it still
  fails, rebuild with `build.sh --fix-bundled-libs` or run
  `desktop/scripts/fix-appimage.sh --remove-bundled-libs <AppImage>` (needs `appimagetool` in
  `PATH`), which removes the six bundled Wayland/xcb libraries. If needed, use the unpacked `--dir`
  output with its `resources/` folder.
- **No audio in the AppImage** — audio needs `bundleMediaFramework: true` (set by the generated
  config) and the GStreamer plugin directories; on `/usr/lib64` layouts `build.sh` sets
  `GSTREAMER_PLUGINS_DIR` and `GSTREAMER_HELPERS_DIR` automatically. Without it, playback fails with
  `GStreamer element appsink not found` / `autoaudiosink not found`.
- **Icon or window class looks stale** — install the desktop entry as `pop-harness.desktop` with
  `Name=POP Harness`, `Icon=pop-harness`, `StartupWMClass=pop-harness`, log out and back in, and run
  the installer to refresh the icon cache after installing or replacing icons.
- **Notification click does nothing** — check that the desktop notification service is available
  (`consoleHost.isSupported()` reports the backend state). On Linux `org.freedesktop.Notifications`
  must answer and a session bus must exist; on macOS a signed bundle is needed; on Windows the
  Start-menu shortcut carries the app id. The click is delivered by the app run loop; a live click
  on Wayland cannot be automated (use the fake notifier and its click simulator, or click manually).
- **Wayland automation** — live Wayland refuses synthetic input and screen capture. Run automated
  checks under Xvfb (`GDK_BACKEND=x11`); interactive checks stay manual. `TAURI_WEBVIEW_AUTOMATION=true`
  suppresses the native GTK file chooser, which is the expected automation behaviour.
- **Local server fails to start** — `port_in_use` means the configured port in the 7480–7499 range
  (excluding reserved ports) is occupied; free it and choose **Start** or **Restart** on the Local
  server page. `health_timeout` means `/healthz` or `/admin/v1/ui-config` did not answer within 25 s.
  `crash_loop` means 5 crashes in 5 minutes. `binary_unavailable` in a source build means set
  `POPH_BINARY` or `POPH_SERVER_BIN_DIR` with `poph` and `poph-extractor`, or pass `--server-bin`
  when building. Model download failures leave the Console usable and can be retried; inspect
  `<server folder>/logs/poph.log`.
- **Secrets fallback** — without a working OS keyring (for example under Xvfb), `secrets.bin` uses
  `file_0600` (base64 plain text, mode `0600`, folder `0700`) and setup reports the fallback. Install
  and unlock the Secret Service, Keychain or Credential Manager to use `secret_service`.
- **Tray missing** — the tray needs a session bus and `libayatana-appindicator` on Linux (GNOME needs
  the AppIndicator extension). It is visible while the app is backgrounded or the local server is
  active; closing the window with **Keep running when the window is closed** on leaves the app
  reachable through the tray or by launching it again.
- **Start at login does not run** — check the **Start at login** setting on the Local server page
  and the entry for the system: `~/.config/autostart/pop-harness.desktop` on Linux (the `Exec` path
  resolves from `APPIMAGE` when launched from an AppImage), `~/Library/LaunchAgents/<id>.plist` on
  macOS, and the `POP Harness` value under `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` on
  Windows.
- **Window title not updating** — the shell updates the main-thread title on
  `on_document_title_changed` and falls back to the product name for an empty title; the Console's
  unread badge is part of `document.title`.
- **Build in a worktree or on low disk** — the shell is its own Cargo workspace; set
  `CARGO_TARGET_DIR` (the script honours it) and keep debug info off (the script sets
  `CARGO_PROFILE_*_DEBUG=0`). The build needs `desktop/node_modules`; `build.sh` runs
  `pnpm install --frozen-lockfile` for the renderer and `pnpm --dir desktop install` is needed for
  the type check and tests.
- **Fixed-mode test profile** — never edit `desktop/products/test-fixed/product.json` to point at a
  real server; copy the directory and substitute the URL, as the smoke does.
- **Smoke fails** — the script prints the kept temporary root path; inspect the log in `<out>` and
  the disposable server under the temporary root. The suite requires `WebKitWebDriver` and installs
  `tauri-driver` 2.2.0 into the cache when missing.

## Related

- [Desktop app install and local server](../getting-started/desktop.md) — install, first-run setup,
  backup and restore, switching servers, troubleshooting and uninstall for users.
- [Console notifications](notifications.md) — browser and platform notification matrix and manual
  test steps.
- [Console reference](../reference/console.md) — Console screens, including notification settings.
- [`desktop/README.md`](../../desktop/README.md) — the desktop package layout and commands.
- [`docs/reference/configuration.md`](../reference/configuration.md) — `poph.toml` and environment
  variables for the server.
