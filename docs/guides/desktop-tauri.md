# Desktop shell on Tauri

The Tauri 2 shell is a second desktop shell for the POP Harness Console, built in parallel with the
Electron shell in `desktop/`. It loads the server's own Console in a WebKitGTK webview, reuses the
four local pages from the Electron renderer unchanged, and ports the main-process logic to Rust.
Every artifact carries the ` (Tauri)` suffix and its own identity, data folders and local server
folder, so both shells install side by side without sharing state. Scope: Linux x64 on the target
host (Fedora 44, GNOME 50.6 on Wayland, WebKitGTK 2.54.3, Tauri 2.13.1, wry 0.58.2, tao 0.38.0,
Rust 1.100.0); macOS, Windows, release packaging, signing and auto-update are out of scope for this
phase. The Electron shell is documented in [Desktop app (Electron)](desktop-app.md); the user
installation guide is [Desktop app install and local server](../getting-started/desktop.md).

Code: `desktop-tauri/` (its own Cargo workspace, excluded from the root workspace) and
`desktop-tauri/scripts/`.

## Architecture

The shell is a Rust port of the Electron main process with the renderer reused. The Electron
renderer sources under `desktop/src/renderer` are built unchanged by `desktop/vite.renderer.config.ts`
and served as the Tauri frontend; the bridge contracts stay `window.desktop` and
`window.consoleHost` version 2 from `desktop/src/shared/bridge.ts`. A Node sidecar running the
TypeScript main process was rejected: it keeps a Node runtime alive, defeats the memory comparison
and adds a second IPC hop.

### D1 — Rust port of the main process, renderer reused

`desktop-tauri/` is a Cargo workspace with two crates:

| Crate / folder | Role |
| --- | --- |
| `desktop-tauri/core` (`poph-desktop-tauri-core`) | Pure logic with no GTK or Tauri dependency: product profile, variant, settings, URL normalization, probe, shell state machine, navigation guards, locale, geometry, notifications rules, background/autostart, and the local server (`local/`: paths, binaries, child environment, `poph.toml`, port policy, secrets, logs, provisioner, supervisor, controller, LLM connection test). Unit-tested in CI without GTK. |
| `desktop-tauri/app` (`poph-desktop-tauri-app`) | Tauri glue and the `pop-harness-tauri` binary: window, WebKitGTK webview hooks, IPC commands, runtime capabilities, menu, tray, notifications backend, downloads, single instance, window state, title sync, background and quit handling. |
| `desktop-tauri/web` (`@vallewillian-source/pop-harness-desktop-tauri-web`) | TypeScript bridge shims (`window.desktop`, `window.consoleHost`) typed against `desktop/src/shared/bridge.ts`, bundled by esbuild into the committed `desktop-tauri/app/gen/bridge-init.js`. |
| `desktop-tauri/variant.json` | The suffix set (`{"nameSuffix":" (Tauri)","executableSuffix":"-tauri","identifierSuffix":".tauri","dataDirSuffix":"-tauri"}`) applied at build time and at startup. |
| `desktop-tauri/scripts/` | `build.sh`, `fix-appimage.sh`, `tauri-config.mjs`, `test.sh`, `typecheck.sh` and the config script tests. |

The app binary embeds the bundled bridge script with `include_str!("../gen/bridge-init.js")`; the
committed bundle carries no server origin. `desktop-tauri/scripts/typecheck.sh` runs
`node desktop-tauri/web/scripts/build.mjs --check`, which fails when the committed file is stale.

### D2 — One window, one webview that navigates

There is a single `main` window with one webview (default 1440×900, minimum 960×640). It navigates
between the local pages served at `tauri://localhost/connect.html`, `offline.html`, `setup.html` and
`local-server.html`, and the configured server origin. The Console is loaded directly at the server
URL — no proxying and no custom protocol for the remote Console. Electron also closes the remote
view on **Change server**, so the navigation model matches. The initial navigation guard policy is
the local-content policy while a local page is visible and the remote policy on the server origin.

The packaged frontend comes from `build.sh`, which runs Vite on the unchanged Electron renderer
into a staging directory and generates the Tauri configuration with that directory as
`frontendDist`. The committed `desktop-tauri/app/ui/index.html` is only a placeholder for builds
that do not run the renderer step.

### D3 — Bridges by initialization script and Tauri IPC

A WebKitGTK document-start `UserScript` (top frame only) is rebuilt per server origin as
`window.__POPH_SERVER_ORIGIN__=<json>;` followed by the bridge bundle. It is installed with
`UserContentInjectedFrames::TopFrame` and `UserScriptInjectionTime::Start`, replaced when the
server origin changes, and defines:

- `window.desktop` only when the page origin is `tauri://localhost` (the 20 methods from
  `desktop/src/shared/bridge.ts`: `getServer`, `testServer`, `saveServer`, `cancel`, `retry`,
  `locale`, `localState`, `localCheck`, `localRunStep`, `localCancel`, `localSettingsGet`,
  `localSettingsSet`, `localStart`, `localStop`, `localRestart`, `localRevealToken`,
  `localOpenFolder`, `choose`, `localTestLlm`, `backToChoice`).
- `window.consoleHost` only when the page origin equals the configured server origin. The object is
  frozen and carries `version: 2`, `isSupported`, `notify`, `localSession` and `onActivate`.
- Nothing on any other origin.

Both bridges call Tauri commands through `window.__TAURI_INTERNALS__.invoke`. Event listening for
`onActivate` goes through `plugin:event|listen` / `plugin:event|unlisten` with
`transformCallback` and the current webview label; the later Tauri event API is used because
`__TAURI_INTERNALS__.listen` does not exist in Tauri 2.13.1. Access is enforced twice: a Tauri ACL
and a Rust origin check on every command (see [Security model](#security-model)).

### D4 — Distinct identity everywhere

`desktop-tauri/variant.json` is applied to the unchanged `product.json` at build time by
`tauri-config.mjs`, and at runtime by the app when the loaded product name does not already carry
the suffix. For the `pop-harness` profile:

| Field | Electron | Tauri |
| --- | --- | --- |
| Product name | POP Harness | POP Harness (Tauri) |
| Binary / Wayland app_id / `StartupWMClass` / icon name | `pop-harness` | `pop-harness-tauri` |
| Desktop entry | `pop-harness.desktop` | `pop-harness-tauri.desktop` (installation name); embedded AppImage entry `POP Harness (Tauri).desktop` |
| Identifier (settings/data folder) | — | `io.github.vallewillian-source.popharness.tauri` |
| Local server folder | `~/.local/share/pop-harness/server` | `~/.local/share/pop-harness-tauri/server` |
| Autostart entry | `pop-harness.desktop` in `~/.config/autostart` | `pop-harness-tauri.desktop` in `~/.config/autostart` |
| Version | `desktop/package.json` (0.3.0) | `desktop/package.json` (0.3.0) |

Another product keeps its own profile in its own repository; the same suffixes are derived from
its `productName`, `executableName` and `appId` (`<appId>.tauri`).

### D5 — Local server parity

The managed local server is part of this shell's first phase: the bundled `poph` and
`poph-extractor` resources under `server/`, choice page, setup wizard, provisioning steps, supervisor,
local-server page, secrets, logs, tray, keep-running, start at login and automatic Console sign-in
through `consoleHost.localSession` behave like the Electron shell. The process is spawned with
`tokio::process` / standard process handling (no Tauri shell plugin) and the child environment is
built from the Electron allow-list described in [Security model](#security-model).

### D6 — Products stay where they are

The POP Harness profile stays in `desktop/products/pop-harness` and is reused unchanged; the
`pop-harness/desktop-tauri/scripts/build.sh --product <dir>` interface accepts any product profile
directory containing `product.json` and `icons/`. Another product ships its profile and icons in its
own repository and calls `build.sh` with its own directory. No other product's name or files live
in this repository.

## Parity matrix

Status of each Electron-to-Tauri row. **Pass** means the code is implemented and proven by unit
tests and/or a dev-run proof on the target host (Fedora 44, GNOME 50.6 on Wayland, WebKitGTK
2.54.3, Rust 1.100.0, 2026-12-21); **Pending smoke** or **Pending live check** means the
implementation and unit/dev proof are present but the smoke spec (TAU-13, not merged in this tree at
the time of writing) or the integration check (TAU-16) has not run yet. Test paths are under
`desktop-tauri/`.

| # | Electron behaviour | Tauri implementation | Status and where verified |
| --- | --- | --- | --- |
| P1 | `consoleHost.version` = 2 | Frozen object from the init script on the server origin | Pass: `web/src/console-host-bridge.test.ts`, `web/src/init.test.ts`; TAU-02 spike and TAU-08/TAU-11 dev runs |
| P2 | `consoleHost.isSupported()` | `console_host_is_supported` → `notify-rust` server information | Pass: `core/tests/notifications.rs`; TAU-10 dev run with native and fake backends. Smoke TSK-13 pending |
| P3 | `consoleHost.notify({title,body,tag,url,silent})` | `console_host_notify`; core validation, 10 per 10 s rate limit, LRU 16, tag replacement; `notify-rust` 4.19.1 with bundled icon | Pass: `core/tests/notifications.rs` (30 tests); TAU-10 fake and live native dev runs. Live GNOME pointer click pending TAU-16 |
| P4 | `consoleHost.onActivate(cb)` and click → present + activate | Notification action `default` → `wait_for_action_async` → `present()` → `emit_to(webview, "console-host-activate", path)` after stale checks; init script listens through the Tauri event plugin | Pass (mechanism): core notification tests; TAU-10 fake notifier and mock D-Bus click dev runs. Live click pending TAU-16 |
| P5 | `consoleHost.localSession()` origin-bound, 1/s | `console_host_local_session`: current webview origin equals managed local origin, `serverKind = local`, token in secrets, 1/s | Pass: `app/src/console_host.rs` unit tests; TAU-11 dev run (grant, rate limit, non-local origin returns null) |
| P6 | `window.desktop` 20 methods | 20 `desktop_*` commands with the same JSON shapes (`serde` camelCase), local capability and origin check on `tauri://localhost` | Pass: `core/tests/ported.rs`, `app/src/ipc_local.rs` unit tests, `web/src/desktop-bridge.test.ts`; TAU-08/TAU-11 dev runs |
| P7 | Isolation: no `desktop` on remote, no `consoleHost` on local, popups get nothing | Init script origin switch + static/runtime ACL + Rust origin check | Pass: `core/tests/guards.rs`, `web/src/init.test.ts`; TAU-08/TAU-10/TAU-11 dev runs (remote `desktop_*` refused by ACL) |
| P8 | Navigation allowlist, external opener, denied schemes | `on_navigation` with ported `decide_navigation`; opener through `xdg-open` (250 ms dedupe) | Pass: `core/tests/guards.rs`; TAU-02/TAU-08/TAU-09 dev runs |
| P9 | `window.open` policy | `on_new_window` with ported `decide_window_open`; same-origin `blob:` opens a child `WebviewWindow` without bridges | Pass: `core/tests/guards.rs`; TAU-08 dev run |
| P10 | Permission allowlist | WebKitGTK `permission-request` via `with_webview`: notifications, clipboard-read and fullscreen for the server origin; media, geolocation and others denied | Pass: `core/tests/guards.rs`; TAU-08 implementation. Smoke TSK-10 pending |
| P11 | Local pages CSP and headers | `app.security.csp` equals the Electron policy with `connect-src 'self' ipc: http://ipc.localhost` | Pass: `app/tauri.conf.json`; TAU-02 proved remote IPC under the Console CSP through the `postMessage` fallback. Smoke TSK-10 pending |
| P12 | Connect / probe / refusals / saved server | Core `probe` and `shell` state machine; 5 s probe timeout with the same error codes | Pass: `core/tests/shell.rs`, `core/tests/ported.rs`; TAU-08 dev run |
| P13 | Change server… / Cancel | Menu item → `open_change_server_from_menu` | Pass: `app/src/menu.rs` unit tests; TAU-08/TAU-09 dev runs. Smoke TSK-05 pending |
| P14 | Offline page and 10 s retry | Core shell plus one-second tick timer; load failure through WebKitGTK `load-failed` | Pass: `core/tests/shell.rs` (43 tests). Smoke TSK-06 pending |
| P15 | Fixed mode (no connect page, no Server menu) | Profile `fixed` mode | Pass: `core/tests/shell.rs`; `test-fixed` unpacked build in TAU-12; TAU-09 dev run menu check. Smoke TSK-11 and live check pending |
| P16 | Token session parity (`sessionStorage` per window) | Same webview behaviour | Implemented; smoke TSK-12 pending |
| P17 | Account session persists (`pop_auth_refresh` cookie) | WebKitGTK persistent cookie store in the webview data directory | Implemented; live relaunch check pending TAU-16 |
| P18 | Window title equals page title | `on_document_title_changed` → `run_on_main_thread(set_title)`, product name fallback for empty title | Pass: `app/src/title.rs` unit tests; TAU-09 dev run showed the unread badge title. Live check pending TAU-16 |
| P19 | Menu (Edit roles, View zoom/reload/devtools, Window) | Tauri `Menu` predefined items and custom zoom through `set_zoom`; menu bar hidden with Alt+C toggle on Linux (Alt alone does not toggle) | Pass: `app/src/menu.rs` unit tests; TAU-09 dev run under Xvfb. Manual check pending TAU-16 |
| P20 | Single instance per user-data directory | `flock` on `instance.lock` plus Unix socket `instance.sock` in the user-data directory | Pass: `app/src/single_instance.rs` unit tests; TAU-09 dev run (second launch exits). Smoke TSK-04/16 pending |
| P21 | Window state persistence and clamp | Core `geometry` and settings schema 2; restore clamps to monitor work areas | Pass: `core/tests/ported.rs`, `app/src/window_state.rs` tests; TAU-09 dev run saved bounds |
| P22 | Theme background colour | `set_background_color` from GTK dark preference (`#151719` dark, `#ffffff` light) | Pass: `app/src/window_state.rs` tests; TAU-09 dev run |
| P23 | Downloads (save dialog in Electron) | `on_download` saves into the XDG download directory with a unique name, then shows a **Saved <file>** notification | Pass: `app/src/downloads.rs` tests; TAU-09 dev run (two files, no overwrite). Live check pending TAU-16 |
| P24 | Uploads (`<input type=file>`) | WebKitGTK default GTK file chooser | Pass (direct run): TAU-02 opened and cancelled the native chooser; WebDriver automation suppresses the default chooser. Live check pending TAU-16 |
| P25 | Clipboard copy (token copy, Console copy buttons) | WebKitGTK clipboard access enabled on the server origin and disabled on local pages; clipboard-read permission for the server origin | Implemented; smoke TSK-16 and live check pending |
| P26 | Choice page / setup wizard / provisioning steps | Core `provisioner` and controller, IPC `desktop_local_*` | Pass: `core/tests/provisioner.rs`, `core/tests/controller.rs`; TAU-11 dev run (setup, fake LLM, install, done). Smoke TSK-14/15/18 pending |
| P27 | Supervisor lifecycle | Core `supervisor` over `tokio::process`, stdin EOF stop, health wait, backoff, crash loop | Pass: `core/tests/supervisor.rs`; TAU-11 dev run against real `poph` |
| P28 | Secrets, child env allow-list, loopback port policy | Core `secrets` (`keyring` Secret Service with AES-256-GCM, else `file_0600`), `child_env`, `port` | Pass: `core/tests/local.rs`, `core/tests/provisioner.rs`; TAU-11 dev run (`poph.toml` and `secrets.bin` 0600, no key in config). Smoke TSK-15 pending |
| P29 | Log capture, redaction, rotation | Core `log_file` and `redact` (10 MiB × 3, 40 recent lines) | Pass: core local tests. Smoke TSK-15 pending |
| P30 | Local server page (status, start/stop/restart, folders, provider, token reveal, mode switch) | IPC commands and the reused page | Pass: `app/src/ipc_local.rs` validation tests; TAU-11 dev run for state, token, folders and settings. Smoke TSK-16/17 pending |
| P31 | Tray (Open, Local server…, Quit) | Tauri `TrayIconBuilder` with libayatana appindicator | Pass (unit): `app/src/tray.rs` tests for menu model, dispatch and icon. Live tray pending TAU-16 |
| P32 | Keep running on close and `--background` | Close-request interception and start-hidden flag | Pass: `core/tests/background.rs`, `app/src/background.rs`; TAU-11 dev run |
| P33 | Start at login (`~/.config/autostart/<exe>.desktop`) | Core port of `background.ts` with the variant executable name and `--background` | Pass: `core/tests/background.rs`; TAU-11 dev run wrote the autostart file. Live check pending TAU-16 |
| P34 | Quit stops local server (12 s bound), no orphan | `RunEvent::ExitRequested` → prevent, stop, exit | Pass: TAU-11 dev run and quit probe (242 ms and 110 ms; state `stopped`, port free, no orphan `poph`) |
| P35 | Schema-1 settings migration | Core `settings` schema 2 with migration from schema 1 | Pass: `core/tests/ported.rs`, settings tests. Smoke TSK-19 pending |
| P36 | User-agent suffix | `WebviewWindowBuilder` webview settings user agent: `PopHarnessDesktop/<version> (<profile id>)` | Pass: TAU-08/TAU-11 dev runs. Smoke TSK-10 pending |
| P37 | Fake notifier and click simulator (smoke) | `POPH_SMOKE_FAKE_NOTIFIER_LOG` plus `--pop-smoke-notifier` in debug/unpacked builds; smoke-only `smoke_notify_click` command | Pass: `core/tests/notifications.rs`; TAU-10 fake notifier dev run. Smoke TSK-13 pending |
| P38 | Renderer sandbox, fuses, cookie encryption | **Accepted gap**: no web-process sandbox by default, cookies plain text, no fuses equivalent | Accepted gap; see [Security model](#security-model) and [Platform findings](#platform-findings) §7 |
| P39 | macOS/Windows builds, release workflow, AUMID | **Out of scope** for this phase | — |
| P40 | Initial keyboard focus | `focus_webview` on window attach and on focus gained | Implemented; live observation pending TAU-16 |

## Security model

The shell keeps the Electron security decisions and adds the Tauri IPC boundary:

- **One webview, no Node runtime.** The Console is loaded top-level from its own server origin, so
  login, cookies, SSE, modules and access rules are those of the server. Local pages are served by
  the app at `tauri://localhost/*.html`. `withGlobalTauri` is `false`; there is no Node integration
  and no Tauri shell plugin.
- **CSP.** Local pages use
  `default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost`
  (`desktop-tauri/app/tauri.conf.json`). The `ipc:` and `http://ipc.localhost` sources are added to
  the Electron local policy because the local pages call Tauri commands; the local pages make no
  other network request. The remote Console keeps its own server CSP. The spike proved that under
  the Console's `connect-src 'self'`, `invoke` calls travel through Tauri's `postMessage` fallback
  and still return objects, so no Console change is needed.
- **Bridge origin isolation.** The document-start script defines `window.desktop` only on
  `tauri://localhost`, `window.consoleHost` (frozen, `version: 2`) only on the configured server
  origin, and nothing on other origins. The origin is not in the committed bundle; it is prefixed
  per navigation as `window.__POPH_SERVER_ORIGIN__`. The script is installed for the top frame only
  (Tauri on Linux cannot distinguish main-frame from same-webview iframe requests, so the Rust
  origin check mirrors the same webview URL rule).
- **ACL, two layers.** Local commands are granted by the static capability
  `desktop-tauri/app/capabilities/local.json` to window and webview `main` on local content only:
  the 20 `desktop_*` commands. Remote commands are granted by a runtime capability created with
  `CapabilityBuilder` (`dynamic-acl`) for each configured server and login origin, named
  `remote-console-<sanitized-origin>`, `local: false`, remote pattern `<origin>/*`, with only
  `allow-console-host-is-supported`, `allow-console-host-notify`,
  `allow-console-host-local-session`, `core:event:allow-listen` and
  `core:event:allow-unlisten`. Capabilities are added per origin as the guard context changes and
  kept for the process lifetime; the per-command origin check and the navigation guard enforce the
  current origin, so an old capability grants nothing from a different webview origin. The
  `allow-smoke-notify-click` permission is added to the runtime capability only when the fake
  notifier is active.
- **Rust origin re-check on every command.** `desktop_*` commands accept only a webview whose
  current URL origin is `tauri://localhost` and whose path is one of `/connect.html`,
  `/offline.html`, `/setup.html`, `/local-server.html`, rejecting backslashes and encoded
  dot/slash sequences. `console_host_*` commands accept only a webview whose current URL origin
  equals the configured server origin. `localSession` additionally requires the managed local
  origin, `serverKind = local`, a token in `secrets.bin`, and grants at most one token per second.
  A refusal returns `Untrusted IPC sender`.
- **Navigation and window opening.** The ported `decide_navigation` allows only the app origin
  while local content is shown and the configured server/login origin on remote content, refuses
  credentials in URLs, passes foreign `http(s)`, `mailto:` and `tel:` main-frame targets to
  `xdg-open` (deduped for 250 ms) and denies them in-app; other schemes such as `file:` are denied.
  `decide_window_open` sends external `http(s)`, `mailto:` and `tel:` to the opener, allows a
  same-origin `blob:` only from a same-origin opener in a child `WebviewWindow` labelled `window-N`
  with the same navigation guard and no bridge, and denies everything else.
- **Permissions.** WebKitGTK `permission-request` is allowed only for the configured server origin
  and only for `notifications`, `clipboard-read` and `fullscreen`; media, geolocation, pointer
  lock, device info, media keys, website data access, missing-media-plugin installation and all
  other requests are denied. WebKitGTK JavaScript clipboard access is enabled while remote content
  is shown and disabled on local pages. The user agent of every page appends
  ` PopHarnessDesktop/<version> (<profile id>)` (kept for Electron parity; the Console does not
  read it today).
- **IPC payloads.** The 20 `desktop_*` handlers validate their arguments with the same limits as
  the Electron IPC validation: server origin canonicalization, cancel actions `back` and
  `change_server`, choice `local` and `remote`, provisioning step ids, folder kinds `data` and
  `logs`, strict local-settings shapes, and provider URL (≤ 2048), model (≤ 256), API key
  (≤ 8192) and locale lengths.
- **Local-server secrets.** `<server folder>/secrets.bin` is a schema-1 JSON envelope
  `{schema, backend, payload}`. With the `secret_service` backend, a random key in the OS Secret
  Service (`keyring` crate, service `pop-harness-tauri`, account `secrets-key`) encrypts the JSON
  record with AES-256-GCM. When the keyring is unavailable, the backend is `file_0600`: base64
  plain text, owner-only `0600`, in a `0700` folder, reported as `fallbackNotice`. The file is
  written atomically through a temporary file with fsync and rename and holds the cipher key
  (`POPH_CIPHER_KEY`, 32 random bytes base64, generated once), the model API key and the local
  admin token. Secrets never appear in `poph.toml`, `state.json`, `settings.json`, logs, child
  arguments or the Console; the only paths that return the admin token are **Reveal token** on the
  trusted local page and the origin-bound `localSession` bridge.
- **Token hash only in `poph.toml`.** The `[admin]` entry stores the Argon2 hash from
  `poph token global` labelled `desktop`; `poph.toml`, `state.json` and `settings.json` are
  written atomically with mode `0600`.
- **Child environment allow-list.** The child gets only `PATH`, `HOME`, `TMPDIR`, `TMP`, `TEMP`,
  `LANG` and `LC_ALL` on POSIX (`USERPROFILE`, `LOCALAPPDATA`, `APPDATA`, `SystemRoot`, `windir`
  and `PATHEXT` are added on Windows), plus `POPH_CIPHER_KEY` and the LLM key (default variable
  `POPH_DESKTOP_LLM_KEY`; the name is validated and cannot collide with the allow-list or the
  cipher key). It never inherits the rest of the parent environment.
- **Loopback only.** `poph.toml` always renders `[server] address = "127.0.0.1"`; port selection
  prefers the configured port, then 7480 and 7481–7499, skipping reserved development ports
  (5232, 5432, 6379, 8045, 8081, 8098, 8110, 9000, 9001, 18491, 18493, 18495, 18496, 18795,
  18796, 18797). The local server has no TLS, LAN bind or Internet exposure.
- **Logs and errors.** Captured `poph` logs replace the current secret values and redact JSON
  secret fields, `key=value` entries, authorization headers, bearer/basic tokens, JWTs and private
  keys before writing. Rotation keeps 3 files of 10 MiB, with 40 recent redacted lines exposed to
  the Local server page. The provisioning output is redacted the same way before it reaches the
  page.
- **Supervisor and quit.** `poph --config <poph.toml> serve --stop-on-stdin-eof` runs in
  `<server folder>` with piped stdio. Health needs `/healthz` and `/admin/v1/ui-config` within 25 s
  (polled every 150 ms with 1 s request timeouts); unexpected exits retry with 1, 2, 5, 10 and 30 s
  backoff and stay `failed` (`crash_loop`) after 5 crashes in 5 minutes. Graceful stop closes stdin
  (10 s), sends `SIGINT` (2 s), then kills; app quit stops the server within 12 s and exits with no
  orphan `poph`.
- **Notifications.** `notify` validates title (≤ 120 characters), body (≤ 240), tag
  (`^[A-Za-z0-9:_-]{1,64}$`) and a same-origin path URL (single leading `/`; `//host`, absolute
  URLs and other schemes refused), allows 10 per 10 s per sender, refuses payload icons and uses
  only `<profile_dir>/icons/icon.png` when present, keeps at most 16 live notifications (LRU) and
  replaces a live notification with the same tag. A click revalidates that the server origin is
  unchanged and the webview is still on it before presenting the window and emitting
  `console-host-activate` to that webview; stale clicks are discarded. The fake notifier records
  JSON lines to the absolute path in `POPH_SMOKE_FAKE_NOTIFIER_LOG` only in debug/unpacked builds
  (packaged release ignores it unless the explicit `--pop-smoke-notifier` flag is passed) and is
  the only case where `smoke_notify_click` is granted.

### Accepted gaps

- **Plain-text cookies.** WebKitGTK stores cookies in its webview data directory without OS cookie
  encryption. The app directories it creates are `0700` (settings files `0600`); files WebKitGTK
  creates inside keep WebKitGTK's own modes. There is no Electron `EnableCookieEncryption`-like
  fuse.
- **No web-process sandbox by default.** On this host a default launch runs `WebKitWebProcess` and
  `WebKitNetworkProcess` without a sandbox (`NoNewPrivs` 0, `Seccomp` 0, same namespaces). Setting
  `WEBKIT_FORCE_SANDBOX=1` in the environment before the first web process makes WebKitGTK spawn
  `bwrap` and `xdg-dbus-proxy` (new mount and pid namespaces, `NoNewPrivs` 1, `Seccomp` 2) and page
  load plus IPC still work. Rust 2024 forbids `set_var` under the workspace's `unsafe_code =
  "forbid"`, so the app does not set it in-process and the build script and desktop entry do not
  add it; enable it through the launcher environment when wanted. `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`
  is the WebKitGTK switch that disables the sandbox; the app never sets it.
- **No fuses.** The Electron fuse set (ASAR integrity, Node options, inspect arguments, cookie
  encryption) has no equivalent in a Rust binary; the app ships no ASAR.
- **Downloads without a save dialog.** A download is saved directly into the XDG download directory
  with a unique name and a native **Saved <file>** notification whose click opens the folder; a GTK
  save dialog is deferred.
- **Single-user machine assumption.** The first phase targets one desktop user on the target Linux
  host; macOS/Windows builds, signing, notarization, auto-update and public release are out of
  scope.

## Data folders

All folders are separate from the Electron apps; no profile, cookie or local-server data is shared
or migrated.

| What | Path (default; environment overrides respected) | Notes |
| --- | --- | --- |
| App settings | `$XDG_CONFIG_HOME/io.github.vallewillian-source.popharness.tauri/settings.json` (`~/.config/...`) | Schema 2 (`schema`, `server`, `serverKind`, `window{bounds,maximized}`, `local{startAtLogin,keepRunning}`), mode `0600`; a schema-1 file is migrated on load. |
| Single-instance lock and socket | same folder: `instance.lock`, `instance.sock` | `flock` held for the process life; a second launch sends `present` to the socket and exits. |
| Webview data (cookies, storage) | `$XDG_DATA_HOME/io.github.vallewillian-source.popharness.tauri/` (`~/.local/share/...`) | Tauri's app data directory for the identifier. With `--pop-user-data=<dir>`, settings move to `<dir>` and webview data to `<dir>/webview` (created `0700`). |
| Local server | `$XDG_DATA_HOME/pop-harness-tauri/server` (`~/.local/share/pop-harness-tauri/server`) | `poph.toml`, `state.json`, `secrets.bin`, `data/`, `logs/poph.log`; `state.json`, `poph.toml` and `secrets.bin` are `0600`, the server folder `0700`. `--pop-server-data=<dir>` overrides it. |
| Autostart | `$XDG_CONFIG_HOME/autostart/pop-harness-tauri.desktop` (`~/.config/autostart/...`) | Written when `local.startAtLogin` is true and removed when false; content has `Exec=<AppImage or executable> --background`, `Name=POP Harness (Tauri)`, `X-GNOME-Autostart-enabled=true`, mode `0644`. |
| Downloads | `$XDG_DOWNLOAD_DIR`, else `XDG_DOWNLOAD_DIR` in `$XDG_CONFIG_HOME/user-dirs.dirs`, else `~/Downloads` | Unique names `name (1).ext`; existing files are never overwritten. |
| Bundled resources (packaged) | Tauri resource directory (`product.json`, optional `tray.png`, `server/poph`, `server/poph-extractor`) | Used by the packaged app; the local server folder above is separate. |

Command-line flags and environment used by the shell:

| Flag / variable | Effect |
| --- | --- |
| `--pop-product <dir>` | Product profile directory when running from source (presence also marks the build as unpackaged); packaged builds read the bundled `product.json` and refuse to need it. |
| `--pop-user-data[=<dir>]` | Override the app settings folder (and put webview data under `<dir>/webview`). |
| `--pop-server-data <dir>` | Override the local server folder. |
| `--url <url>` | Development flag: open the given URL directly and scope the bridge and runtime capability to its origin. |
| `--background` | Start hidden (used by the autostart entry). |
| `--pop-smoke-notifier` | Allow the fake notifier in a packaged-style launch when `POPH_SMOKE_FAKE_NOTIFIER_LOG` is set. |
| `POPH_SMOKE_FAKE_NOTIFIER_LOG` | Absolute path of the fake notifier JSON-lines sink (debug/unpacked builds, or with the flag above). |
| `POPH_BINARY`, `POPH_SERVER_BIN_DIR`, `POPH_EXTRACTOR_BINARY` | Resolve `poph` and `poph-extractor` for unpacked/local-server runs; packaged builds use `resources/server/`. |

## Building and packaging

System prerequisites on Fedora (installed by the owner checkpoint `TAU-00`):

```bash
sudo dnf install webkit2gtk4.1-devel javascriptcoregtk4.1-devel libsoup3-devel gtk3-devel \
  librsvg2-devel libayatana-appindicator-gtk3 libayatana-appindicator-gtk3-devel libxdo-devel \
  patchelf squashfs-tools xorg-x11-server-Xvfb
```

The build also needs Node.js ≥ 22.18, pnpm, Rust 1.100.0 (the repository toolchain) and the Tauri
CLI from `desktop-tauri/node_modules` (`pnpm --dir desktop-tauri install --frozen-lockfile` runs
automatically when missing). ImageMagick `magick` is optional: when present, `build.sh` resizes
`icons/icon.png` to 32, 128, 256 and 512 px; otherwise it copies `icons/icon-512.png` and
`icons/icon.png`.

```bash
bash desktop-tauri/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir with poph and poph-extractor> --output <fresh dir>
bash desktop-tauri/scripts/build.sh --product desktop/products/pop-harness \
  --server-bin <dir> --dir --output <fresh dir>
```

`build.sh` flags:

- `--product <dir>` (required) — profile directory with `product.json` and `icons/`; validated by
  `desktop/scripts/product-check.mjs`. The path is resolved as given, relative to the repository
  root, or relative to `desktop/`.
- `--output <dir>` (required) — receives the artifact. Nothing is installed or published.
- `--server-bin <dir>` — required when `server.local = true` and refused for profiles without it
  (`test-fixed`, for example). The directory must contain `poph` and `poph-extractor`; each binary
  is verified by `desktop/scripts/server-bin-check.mjs` for Linux x86-64 (ELF) and bundled under
  `server/`. Profiles with `server.local = true` must not be built without it.
- `--dir` — build an unpacked binary (`tauri build --no-bundle`) instead of an AppImage. The output
  directory receives `<executable>-tauri` (for example `pop-harness-tauri`) and `resources/` with
  `product.json`, optional `tray.png`, and `server/poph` + `server/poph-extractor`.
- `--fix-bundled-libs` — pass `--remove-bundled-libs` to `fix-appimage.sh` (see below).
- `-h`, `--help` — usage.

What the script does: reads the version from `desktop/package.json` (0.3.0); applies `variant.json`
through `desktop-tauri/scripts/tauri-config.mjs`; builds the Electron renderer pages unchanged with
`pnpm exec vite build --config desktop/vite.renderer.config.ts` into a staging directory; rebuilds
the bridge bundle (`desktop-tauri/web/scripts/build.mjs`); generates the Tauri configuration and
desktop template; and runs `tauri build --config <staging>/tauri.conf.json` (`--bundles appimage` or
`--no-bundle` for `--dir`). It sets `CARGO_TARGET_DIR` (default `desktop-tauri/target`),
`CARGO_PROFILE_DEV_DEBUG=0`, `CARGO_PROFILE_TEST_DEBUG=0`, `CARGO_PROFILE_RELEASE_DEBUG=0`,
`NO_STRIP=1` and `APPIMAGE_EXTRACT_AND_RUN=1`. On hosts with the `/usr/lib64` GStreamer layout it
also exports `GSTREAMER_PLUGINS_DIR=/usr/lib64/gstreamer-1.0` (when `/usr/lib/gstreamer-1.0` is
absent) and `GSTREAMER_HELPERS_DIR=/usr/libexec/gstreamer-1.0`, because the Tauri bundler otherwise
fails with `could not find plugins directory: /usr/lib/gstreamer-1.0`.

The AppImage builds with `bundleMediaFramework: true`, which bundles the GStreamer plugins needed
for console audio (`appsink`, `autoaudiosink`) and adds about 79.5 MiB (the spike grew from 101.15
MiB to 180.67 MiB; the TAU-12 build with server binaries was 202.96 MiB, 212,818,424 bytes).

After building the AppImage, `build.sh` runs `fix-appimage.sh` in reporting mode, extracts the
image and verifies that the embedded desktop entry has `Name` ending in ` (Tauri)`,
`StartupWMClass=<executable>-tauri` and `Icon=<executable>-tauri`, and that bundled `poph` and
`poph-extractor` are present and ELF x86-64. It then copies the image to
`<output>/<executable>-tauri-<version>-x86_64.AppImage` (for example
`pop-harness-tauri-0.3.0-x86_64.AppImage`) and prints its size and sha256. `--dir` prints the
binary path, size and sha256.

`desktop-tauri/scripts/fix-appimage.sh` addresses the blank-window library set of the `tauri#15976`
family: `libwayland-cursor.so.0`, `libwayland-egl.so.1`, `libwayland-server.so.0`,
`libxkbcommon.so.0`, `libxcb-render.so.0` and `libxcb-shm.so.0` under `usr/lib/`. By default it
removes nothing and reports how many of the six are bundled. With `--remove-bundled-libs` (or
`build.sh --fix-bundled-libs`) it removes them from `usr/lib/`; an extracted AppDir is patched in
place, and an AppImage is repacked and needs `appimagetool` in `PATH`. The target host renders with
the libraries present, so the default build does not remove them.

### Tests and CI

CI runs the core crate and the web shim tests only; it installs no GTK packages:

```bash
bash desktop-tauri/scripts/test.sh       # cargo test -p poph-desktop-tauri-core + web vitest
bash desktop-tauri/scripts/typecheck.sh  # tsc + bridge bundle freshness check
```

The app crate (`poph-desktop-tauri-app`) and the full Tauri build need the GTK/WebKit system
packages and run on the local host:

```bash
cargo fmt --manifest-path desktop-tauri/Cargo.toml --all -- --check
cargo clippy --manifest-path desktop-tauri/Cargo.toml \
  -p poph-desktop-tauri-core -p poph-desktop-tauri-app --all-targets --locked -- -D warnings
cargo test --manifest-path desktop-tauri/Cargo.toml -p poph-desktop-tauri-core --locked
cargo test --manifest-path desktop-tauri/Cargo.toml -p poph-desktop-tauri-app --locked
```

Running from source without packaging: build the renderer pages into `desktop-tauri/app/ui` with
`pnpm --dir desktop exec vite build --config desktop/vite.renderer.config.ts --outDir
desktop-tauri/app/ui` (the committed placeholder `index.html` has no pages), then
`cargo build --manifest-path desktop-tauri/Cargo.toml -p poph-desktop-tauri-app --locked` and run
`desktop-tauri/target/debug/pop-harness-tauri --pop-product desktop/products/pop-harness
--pop-user-data <temp dir> --pop-server-data <temp dir>`. For local-server runs from source, point
`POPH_SERVER_BIN_DIR` (or `POPH_BINARY`) at a build of `poph` and `poph-extractor`. `--url <url>`
opens one URL directly for inspection. A packaged build is identified by the absence of
`--pop-product` and reads the bundled resources.

## Installing

`build.sh` does not install anything. The installation contract keeps the Tauri app distinguishable
from the Electron app in the GNOME app grid and matches the Wayland app_id:

- Product name: **POP Harness (Tauri)** (Electron: **POP Harness**).
- Executable, Wayland app_id, `StartupWMClass` and icon name: `pop-harness-tauri`.
- Installed desktop entry: `~/.local/share/applications/pop-harness-tauri.desktop` (or the
  equivalent in `$XDG_DATA_HOME/applications`). The AppImage's embedded desktop entry is named
  `POP Harness (Tauri).desktop` because the bundler names it after the product name; an installer
  renames it or writes a desktop entry with the executable basename so the window matches its
  launcher.
- The desktop entry must carry `Name=POP Harness (Tauri)`, `Exec=<installed AppImage or
  executable>`, `Icon=pop-harness-tauri`, `StartupWMClass=pop-harness-tauri`, `Terminal=false` and
  `Type=Application`; `Categories` comes from `linuxCategory` (`Network` maps to `Utility`).
- Copy the AppImage as `pop-harness-tauri.AppImage` (for example under `~/Applications`), or use
  the unpacked `--dir` binary with its `resources/` folder next to it (the fallback install if the
  AppImage fails on a host). The autostart entry resolves the AppImage path from the `APPIMAGE`
  environment variable when the app runs from an AppImage, so launching the installed AppImage
  keeps `Exec` pointing at it.
- Install hicolor icons under the name `pop-harness-tauri` if the desktop should show the product
  icon in menus; the AppImage carries its own icon files.
- Do not install over an Electron desktop entry or Application file; the names, identifiers,
  settings folder, webview data, local server folder and autostart entry are all distinct.

## Smoke suite

The smoke entry point is `desktop-tauri/scripts/smoke.sh`. It is not present in the tree at the
time of writing (the smoke suite task is in progress); the planned contract from the task plan is:

```bash
bash desktop-tauri/scripts/smoke.sh --poph <poph-binary> [--app <unpacked dir>] [--out <dir>]
```

- Without `--app` the script builds an unpacked build with `build.sh --dir`; with `--app` it uses
  an existing unpacked directory. `--poph` points at a disposable token-mode `poph` binary; its
  directory also supplies `poph-extractor`.
- The driver is `tauri-driver` with `WebKitWebDriver`; it runs under `xvfb-run` with
  `GDK_BACKEND=x11` when available, against a disposable `poph`, the fake OpenAI-compatible LLM
  stub, the fake opener (`desktop/smoke/fake-opener.sh`) and the fake notifier
  (`POPH_SMOKE_FAKE_NOTIFIER_LOG`).
- Specs TSK-01 through TSK-19 mirror the Electron DSK-01 through DSK-19 scenarios (connect,
  refusals, token login, relaunch, Change server, offline recovery, external links, navigation,
  isolation, permissions/CSP/UA, fixed mode with `test-fixed`, token session parity, notifications,
  choice, local setup, relaunch/quit, local/remote switch, setup failure, schema-1 migration).
- Outputs go under `--out`: `results.json`, dark/light screenshots and logs.

When the script lands, its exact flags, output layout and spec assertions are the source of truth;
update this section from the script at that point. The current phase's proofs are the core and app
unit tests, the web tests and the WebDriver dev runs recorded in the task evidence (TAU-02,
TAU-08 through TAU-12). Two host facts matter for automation: WebDriver automation with
`TAURI_WEBVIEW_AUTOMATION=true` suppresses the native GTK file chooser, and live Wayland refuses
synthetic pointer input and screen capture, so automation runs under Xvfb.

## Troubleshooting

- **Blank window in the AppImage** — the target host rendered with the bundled Wayland/xcb libraries
  present and without any DMA-BUF workaround. On another host, first try launching with
  `WEBKIT_DISABLE_DMABUF_RENDERER=1`, and then rebuild with `build.sh --fix-bundled-libs` (or run
  `desktop-tauri/scripts/fix-appimage.sh --remove-bundled-libs <AppImage>` with `appimagetool` in
  `PATH`) to drop the six bundled libraries listed under [Building and packaging](#building-and-packaging).
  If the AppImage still fails, use the unpacked `--dir` output with its `resources/` folder.
- **No audio in the AppImage** — audio needs `bundleMediaFramework: true` (set in the generated
  config). Without it playback fails with `GStreamer element appsink not found` and `GStreamer
  element autoaudiosink not found`; if the build failed with `could not find plugins directory:
  /usr/lib/gstreamer-1.0`, export `GSTREAMER_PLUGINS_DIR=/usr/lib64/gstreamer-1.0` and
  `GSTREAMER_HELPERS_DIR=/usr/libexec/gstreamer-1.0` (done automatically on that layout).
- **Notification click does nothing** — check that `org.freedesktop.Notifications` is available
  (`consoleHost.isSupported()` returns the notification backend state); `notify-rust` waits for
  the `default` action and only presents/activates for the current server origin and webview. On
  Wayland a real pointer click on a banner cannot be automated; use the fake notifier
  (`POPH_SMOKE_FAKE_NOTIFIER_LOG` plus `--pop-smoke-notifier` for a packaged-style launch, or a
  debug/unpacked build) and its click simulator, or click manually. There is no notification icon
  in a packaged build if `icons/icon.png` is absent from the resources (see
  [Limitations](#limitations)).
- **Wayland has no synthetic input** — live Wayland refuses synthetic keyboard and pointer events
  and screen capture. Run automated checks under Xvfb with `GDK_BACKEND=x11`; interactive checks
  stay manual. In automation the GTK file chooser is suppressed by
  `TAURI_WEBVIEW_AUTOMATION=true`; test uploads with a direct non-automation launch.
- **Xvfb runs** — start Xvfb (for example `Xvfb :99 -screen 0 1440x900x24`), export
  `GDK_BACKEND=x11` and `DISPLAY=:99`, and use temporary `HOME`, `XDG_CONFIG_HOME`,
  `XDG_DATA_HOME` and `--pop-user-data`/`--pop-server-data` folders. Bare Xvfb has no window
  manager, so window raise/focus and the tray cannot be observed there, and without a session bus
  the tray icon and Secret Service are unavailable (secrets fall back to `file_0600`).
- **Window title not updating** — the shell listens to `on_document_title_changed` and sets the
  title on the main thread, falling back to the product name for an empty title. The Console puts
  its unread badge in `document.title`, so the badge reaches the window title.
- **Generic icon or wrong window class** — install the desktop entry as
  `pop-harness-tauri.desktop` with `StartupWMClass=pop-harness-tauri` and `Icon=pop-harness-tauri`
  and the binary/app_id `pop-harness-tauri`; log out and back in or restart the shell after
  changing desktop entries.
- **Start at login does not run** — check `~/.config/autostart/pop-harness-tauri.desktop` and the
  **Start at login** setting on the Local server page; the setting syncs the file. For an AppImage
  the `Exec` path comes from `APPIMAGE` when the app is launched from the image, otherwise from the
  running executable path.
- **Local server errors** — `port_in_use` means the configured port (7480–7499 range) is occupied;
  free it and use **Start** or **Restart** on the Local server page. `health_timeout` means
  `/healthz` or `/admin/v1/ui-config` did not answer within 25 s. `crash_loop` means 5 crashes in
  5 minutes. `binary_unavailable` in a source build means set `POPH_BINARY` or `POPH_SERVER_BIN_DIR`
  with `poph` and `poph-extractor`, or pass `--server-bin` when building. Model download failure
  keeps the Console usable and can be retried; inspect `<server folder>/logs/poph.log`.
- **Secrets fallback** — without a session keyring (for example under Xvfb), `secrets.bin` uses
  `file_0600` (base64 plain text, mode `0600`, folder `0700`). Install and unlock a Secret Service
  provider to use the `secret_service` backend (AES-256-GCM with the key in the keyring).
- **Tray missing** — the tray needs a session bus and `libayatana-appindicator` (GNOME needs the
  AppIndicator extension). It is visible only when the background mode applies, and closing the
  window with **Keep running when the window is closed** on leaves the app reachable through it or
  by launching again.
- **Build in a worktree or low disk** — the shell is its own Cargo workspace; set
  `CARGO_TARGET_DIR` (the script honors it) and keep the release debug info off (the script sets
  `CARGO_PROFILE_*_DEBUG=0`). The build needs the pinned Tauri CLI and pnpm install (done
  automatically when missing); the manifest check prints a redundant `package.homepage` warning
  that does not fail the build.

## Platform findings

Findings of the TAU-02 spike on the target Linux host (Fedora 44, GNOME 50.6 on Wayland, WebKitGTK
2.54.3, Tauri 2.13.1, wry 0.58.2, tao 0.38.0, Rust 1.100.0) that drove the implementation above.
The spike binary was `desktop-tauri/target/debug/pop-harness-tauri-spike`, built from
`desktop-tauri/app/` with the `poph-desktop-tauri-app` package; the raw logs are not committed.

### 1. Remote-origin IPC under the Console CSP: PASS

- The window loaded the Console at `http://127.0.0.1:18491` (login page, then an authenticated
  organization page). The Console answers with
  `Content-Security-Policy: ... connect-src 'self'; ...`.
- The runtime capability is created in `setup` with `CapabilityBuilder` (feature `dynamic-acl`):
  identifier `spike-remote`, `local(false)`, window and webview `main`, remote URL pattern
  `http://127.0.0.1:18491/*`, permissions `allow-console-host-is-supported` and
  `allow-console-host-ping`. The allow permissions are autogenerated from the app command list in
  `build.rs`.
- The init script defines a frozen `window.consoleHost` (`version: 2`) whose `isSupported()` and
  `ping()` call `console_host_is_supported` and `console_host_ping` through
  `window.__TAURI_INTERNALS__.invoke`.
- Under the Console CSP, `consoleHost.isSupported()` resolved to the boolean `true` and
  `consoleHost.ping()` resolved to a JSON **object** (`typeof` was `object`, not `string`),
  including a nested object and an array: `{ok, kind, origin, url, values: [1, 2, 3], nested:
  {answer, version}}`. The same object result was observed from the authenticated organization
  page after login. The bridge can therefore use `invoke` results directly as structured values;
  no JSON-string fallback is needed.
- The custom-protocol `ipc://` fetch is blocked by the page CSP (`connect-src 'self'`), so the call
  travels through Tauri's `postMessage` fallback; objects still arrive intact in Tauri 2.13.1.
- Refusal works without relying on the init script alone: with the window at a different local
  origin (`http://127.0.0.1:18502`) while the capability names only `http://127.0.0.1:18491/*`,
  both commands reject with `... not allowed on window "main", webview "main", URL: ...`. The same
  rejection occurs after navigating the allowed window to the other origin: the ACL checks the
  webview URL carried by the request at invocation time.
- Limit carried into the app: on Linux Tauri cannot distinguish a main-frame request from an iframe
  request at the same webview; the init script is injected in the main frame only, and the
  Rust-side origin check mirrors the same webview URL rule.

### 2. Window title on Wayland: PASS

- `on_document_title_changed` receives the page title when the page sets `document.title`. Both a
  direct `window.set_title(&title)` inside the handler and the deferred
  `app.run_on_main_thread(move || window.set_title(...))` updated the real window title.
- On the live Wayland session the protocol trace showed `xdg_toplevel.set_title(...)` with the
  probe title after both modes. On X11 (Xvfb) `xprop` showed `_NET_WM_NAME` and `WM_NAME` updated
  to the same title.
- Chosen shape (implemented in `desktop-tauri/app/src/title.rs`): `on_document_title_changed` with
  `run_on_main_thread(set_title)`, with the product name as the fallback for an empty title
  (guards the reported Wayland no-op in wry#1560; it was not observed on this pair of versions,
  but the deferred call costs nothing).

### 3. Native notification click on GNOME: PASS (mechanism), manual click check pending

- Chosen crate: `notify-rust` 4.19.1 (default backend on zbus; no Tauri plugin permission or
  capability needed). `tauri-plugin-notification` 2.8.1 also contains the `on_action` click delivery
  introduced in 2.6 and is an acceptable alternative; it was not needed for the shell.
- Mock D-Bus notification server on a private session bus: the process called `Notify`, the mock
  emitted `ActionInvoked(id, "default")`, and `NotificationHandle::wait_for_action` in Rust
  invoked its callback with `default` (the Rust log recorded `notify_action` and exited on the
  action).
- Live GNOME (gnome-shell 50.6, `org.freedesktop.Notifications`): `Notify` from `notify-rust` was
  accepted (returned id 52-55); the desktop's `CloseNotification` and sender-exit behaviour were
  observed on the bus. The live desktop emitted `NotificationClosed` when the notification was
  closed or the sending process exited.
- Real pointer click on a live GNOME banner could not be automated on this host: Wayland refuses
  synthetic input and screen capture (`grim` fails with "compositor doesn't support the screen
  capture protocol"; `gnome-screenshot` falls back to X11 and fails). Manual check for the
  integration phase: trigger a harmless notification from the Console, click the banner, confirm
  the window is presented and the activation path runs. No real notification was left behind.
- Click simulation on the live desktop is simulated by the mock daemon in evidence; the
  `wait_for_action` callback is the same code path both times. The implemented shell uses
  `wait_for_action_async` plus the fake notifier command for automated tests.

### 4. Wayland app_id equals the binary name: PASS

- The spike binary name was `pop-harness-tauri-spike`. On the live Wayland session the client
  protocol trace contains `xdg_toplevel.set_app_id("pop-harness-tauri-spike")`, with no
  `enableGTKAppId` override.
- Under XWayland (`GDK_BACKEND=x11`) `xprop` reports
  `WM_CLASS(STRING) = "pop-harness-tauri-spike", "Pop-harness-tauri-spike"`.
- A test desktop entry in a temporary `XDG_DATA_HOME`
  (`applications/pop-harness-tauri-spike.desktop`) with `Name=POP Harness (Tauri) Spike`,
  `Exec=pop-harness-tauri-spike %u`, `StartupWMClass=pop-harness-tauri-spike` and
  `Icon=pop-harness-tauri-spike` matches the window id, class and icon name; nothing was installed
  in the user's desktop directories.
- `gdbus call ... org.gnome.Shell.Introspect.GetWindows` answers `AccessDenied: GetWindows is not
  allowed` on this desktop, so the window-to-desktop match was verified with the Wayland protocol
  trace, XWayland `xprop` and the matching desktop entry instead.
- The AppImage's embedded desktop entry is named after the product name (`POP Harness (Tauri).desktop`
  for the real profile) and carries `StartupWMClass=pop-harness-tauri`. `build.sh` verifies the
  embedded `Name`, `StartupWMClass` and `Icon`; the installer names the installed desktop file
  `pop-harness-tauri.desktop`.

### 5. AppImage: PASS

- Built with `tauri build --bundles appimage` (Tauri CLI 2.13.1) and `NO_STRIP=1
  APPIMAGE_EXTRACT_AND_RUN=1`.
- Size without the media framework: 106,068,472 bytes (101.15 MiB). Size with
  `bundleMediaFramework: true`: 189,446,648 bytes (180.67 MiB), a growth of 83,378,176 bytes
  (79.5 MiB) because 240 Fedora GStreamer plugins are bundled. The TAU-12 build with the bundled
  server binaries and media framework produced a 212,818,424-byte (202.96 MiB) AppImage.
- The AppImage opened a non-blank window: under Xvfb the root screenshot shows the rendered page
  (254 colours, non-trivial variance), and on the live Wayland session the protocol trace shows
  `set_app_id`, `set_title` and wl_surface buffer attach/commit with no errors.
- (a) Bundled libraries matching the tauri#15976 family: `libwayland-cursor.so.0`,
  `libwayland-egl.so.1`, `libwayland-server.so.0`, `libxkbcommon.so.0`, `libxcb-render.so.0`,
  `libxcb-shm.so.0` (no `libwayland-client`). Removing them was **not needed** on this host: the
  AppImage rendered with those libraries loaded from the AppDir under Xvfb and ran on live
  Wayland. If another host shows a blank window, the fix list is those six paths under
  `usr/lib/`; `fix-appimage.sh --remove-bundled-libs` removes them.
- (b) `WEBKIT_DISABLE_DMABUF_RENDERER=1` was **not needed** on this host: rendering and protocol
  buffer commits were identical with and without it under Xvfb and on live Wayland.
- (c) `bundleMediaFramework` **is needed for audio** in this AppImage. Without it, playback fails
  with `GStreamer element appsink not found` and `GStreamer element autoaudiosink not found`,
  because the AppRun hook points `GST_PLUGIN_SYSTEM_PATH_1_0` at the AppImage directory that has
  no plugins. With `bundleMediaFramework: true` and the Fedora paths
  `GSTREAMER_PLUGINS_DIR=/usr/lib64/gstreamer-1.0` and
  `GSTREAMER_HELPERS_DIR=/usr/libexec/gstreamer-1.0`, audio plays (`playing` then `ended` and
  advancing `currentTime`). On Fedora the bundler plugin fails out of the box with
  `could not find plugins directory: /usr/lib/gstreamer-1.0`; the two variables fix the build.
  `build.sh` exports them automatically when the `/usr/lib64` layout is present.
- AppImage environment: the AppRun wrapper sets `LD_LIBRARY_PATH` to the AppDir `usr/lib` first,
  and the bundled libraries above were observed mapped from the AppImage extraction directory.

### 6. Read-only Console tour in the spike window: PASS (two data limitations)

Performed with WebDriver (tauri-driver 2.2.0 + `/usr/bin/WebKitWebDriver`) on the local stack
`127.0.0.1:18491` with the test account, no sends, no configuration changes.

- Login form, Home, inbox list, one conversation, emoji picker and dark/light theme all rendered
  correctly at 1440x900 in WebKitGTK 2.54.3.
- The emoji picker opened with 189 emoji entries, categories, search field and recents, and closed
  again; colour emoji rendered correctly.
- Theme toggle from the account menu switched `data-theme` between `dark` and `light` and changed
  the body background from `rgb(21, 23, 25)` to `rgb(206, 213, 220)`; both screenshots render.
- The event stream (`GET /admin/v1/orgs/<org>/events?from=head`, `text/event-stream`) stayed open
  for more than 60 seconds: status 200, four body chunks (56 bytes of keep-alive comments),
  `closedAt` null, the live indicator switched from reconnecting to live. The server flushes the
  response headers only with the first keep-alive tick (15 s), so the Console shows its reconnecting
  state for up to 15 s on every open; this is server/Console timing, not a WebKitGTK bug.
- File chooser: the only inbox conversation in the test organization uses the `test` channel, for
  which the Console disables the composer attachment button (no file input is rendered). The
  Console's upload dialog on the agent library page renders a visible file input and opens. In a
  direct (non-automation) run of the same spike window on a local probe page, clicking a file input
  opened the native GTK file chooser (window title "Select file" localized, transient for the app
  window, 1096x822) and Escape cancelled it; the app stayed alive. With
  `TAURI_WEBVIEW_AUTOMATION=true` the WebKitGTK default file chooser is suppressed (only a tooltip
  appears), so the smoke suite cannot assert the native dialog while automation is on, and must
  not treat the native chooser as Console-specific.
- Inbox list scroll: the test organization has one open inbox conversation (plus three test-chat
  entries on Home), so the list has no overflow (`scrollHeight == clientHeight`); programmatic
  scroll was exercised and is a no-op. Verifying scroll with many conversations needs data the
  read-only tour cannot create.
- Rendering bug list: none observed on the visited screens at 1440x900, dark or light. The only
  visual notes are the light Adwaita GTK file chooser when the app is run without the desktop dark
  preference (the GTK theme is outside WebKit), and the 15 s reconnect label noted above. The
  inbox list, conversation bubbles, emoji picker, right details panel and Home cards lay out
  correctly.

### 7. WebKitGTK web-process sandbox: available before the first web process

- Default launch on this host: unsandboxed. `WebKitWebProcess` and `WebKitNetworkProcess` have the
  same mount, pid, user and network namespaces as the app, `NoNewPrivs` 0 and `Seccomp` 0.
- With `WEBKIT_FORCE_SANDBOX=1` in the environment before the app starts (so before the first web
  process), WebKitGTK spawns `bwrap` and `xdg-dbus-proxy`: `WebKitWebProcess` runs in new mount and
  pid namespaces with `NoNewPrivs` 1 and `Seccomp` 2, and page load plus IPC still work.
- `WEBKIT_FORCE_SANDBOX` no longer disables the sandbox (the library prints that disabling now
  requires `WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1`). Rust 2024 makes `set_var` unsafe and the
  workspace forbids unsafe code, so the app does not set the variable in-process. The product does
  not add it to the launcher or desktop entry; it remains an accepted gap that can be enabled by
  launching with `WEBKIT_FORCE_SANDBOX=1` (see [Accepted gaps](#accepted-gaps)).

### Go/no-go

**GO.** None of the abandonment conditions of the phase 1 plan holds on this host: the remote
Console works with `window.consoleHost` under its CSP without any Console change and returns objects
through the runtime capability; no blocking Console bug appeared in WebKitGTK 2.54.3 in the
read-only tour (login, list, conversation, emoji, theme and a live event stream longer than 60 s);
and the AppImage opens a non-blank window, including on live Wayland.

Open items and their resolution after the implementation waves: `notify-rust` 4.19.1 is the
notification backend and is implemented; the file chooser opens on a direct non-automation launch
(the live upload check is part of integration); the media framework is kept in the AppImage (about
80 MiB, audio works); the live GNOME notification click remains a manual integration check (mock
D-Bus and the fake notifier prove the action path); the web-process sandbox stays an accepted gap
with the `WEBKIT_FORCE_SANDBOX=1` opt-in.

## Shell behaviours

The window and desktop behaviours implemented in `desktop-tauri/app/src/{menu,single_instance,title,downloads,window_state}.rs`:

- **Menu.** Per profile, mirroring the Electron template: File (Quit), Edit (undo, redo, cut,
  copy, paste, select all), Server only for prompt profiles (**Change server…** plus **Local
  server…** when the profile enables the local server), View (reload, force reload, zoom
  reset/in/out, fullscreen, Toggle Developer Tools) and Window (minimize, close). Quit, minimize
  and close are custom items handled in Rust because the muda predefined items for them are
  unsupported on Linux. Zoom state is kept in the app and applied with `set_zoom` in 0.1 steps
  clamped to 0.25–5.0.
- **Menu bar on Linux.** Hidden by default with an Alt+C toggle; Alt alone does not toggle it. Tauri
  exposes no keyboard events, so the toggle hooks the GTK `key-press-event` signal on the webview
  widget: Alt+C with no Ctrl toggles `show_menu`/`hide_menu`, repeat events are ignored, and
  Ctrl+plus/equal, Ctrl+minus and Ctrl+0 drive zoom from the same hook (the menu accelerator for
  zoom-in did not fire reliably under synthetic X11 input, so the GTK hook is the reliable path).
  Proven under Xvfb.
- **Single instance.** Per user-data directory: `flock` on `instance.lock` (held for the process
  life) plus a Unix socket at `instance.sock`. A second launch fails the lock, sends `present` to
  the socket and exits; the first instance shows, unminimizes and focuses its window (a present
  that arrives before the window exists is remembered and consumed when the window state
  attaches).
- **Title sync.** `on_document_title_changed` resolves the page title on the main thread
  (`run_on_main_thread(set_title)`); an empty title on the main window falls back to the product
  name. The Console unread badge reaches the window title because it is part of `document.title`.
- **Downloads.** A download is saved into the XDG download directory under a unique name
  (`name (1).ext`, …) that never overwrites an existing file. On success a native `notify-rust`
  notification "Saved <file>" is shown; activating it opens the folder with `xdg-open`. When
  notifications are unavailable the download still succeeds and the notification failure is
  silent. The unique name is resolved by existence only: reserving the file first made WebKitGTK
  fail the download and delete it.
- **Window state.** Bounds and maximized are persisted in settings schema 2 (`window{bounds,
  maximized}`), debounced on move/resize (300 ms) and synchronously on close-requested/destroyed,
  keeping the last non-maximized bounds while maximized or minimized. Restore clamps the saved
  bounds to the logical work areas of the available monitors (core `geometry`) and centers the
  default 1440×900 when the saved bounds are off-screen. The window background colour comes from
  the GTK dark preference (`gtk-application-prefer-dark-theme`, `#151719` dark, `#ffffff` light).
  The webview is focused when the window state attaches and when the window gains focus.
- **Background mode.** Closing the window hides it instead of quitting when `serverKind` is
  `local`, **Keep running when the window is closed** (`local.keepRunning`) is on, and the local
  server is active. `--background` starts hidden. Tray actions are **Open**, **Local server…** and
  **Quit**. Quit stops an active local server before exiting.

## Related

- [Desktop app (Electron)](desktop-app.md) — the parallel Electron shell, its security model and
  build per platform.
- [Desktop app install and local server](../getting-started/desktop.md) — the user installation
  guide for the desktop app.
- [`desktop-tauri/README.md`](../../desktop-tauri/README.md) — the Tauri shell folder and its
  scripts.
- [`desktop/README.md`](../../desktop/README.md) — the Electron shell folder.

## Limitations

- Linux x64 only on the target host; macOS, Windows, Linux arm64, release workflows, signing,
  notarization, auto-update, Web Push, a GTK save dialog and a public release are out of scope for
  this phase.
- Accepted gaps listed under [Security model](#security-model): plain-text WebKitGTK cookies, no
  web-process sandbox by default (opt-in through `WEBKIT_FORCE_SANDBOX=1`), no fuses.
- The smoke suite `desktop-tauri/scripts/smoke.sh` is not in this tree yet; the parity rows marked
  pending smoke or pending live check (integration phase TAU-16) are not yet closed by those runs.
- The live Wayland pointer click on a GNOME notification banner is a manual check; automation uses
  X11 under Xvfb. Bare Xvfb has no tray and no session bus, so the live tray and keyring paths are
  unit-covered and verified later.
- The current build script bundles `product.json`, an optional `tray.png` and the server binaries as
  resources; `icons/icon.png` is not copied into `resources` yet, so the packaged notification icon
  and the profile logo on the local pages are unavailable (the app falls back to a notification
  without an icon and no logo). This was recorded while wiring notifications and is left for the
  integration change.
- The comparison measurements between the Electron and Tauri shells (bundle size, start time,
  memory, active CPU and rendering differences) are produced by the integration phase, not by this
  guide.
