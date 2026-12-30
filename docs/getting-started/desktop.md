# Desktop app: install and local server

This page installs the POP Harness desktop app on Linux, macOS or Windows and sets up a POP
Harness server on the same computer, or connects the app to an existing server. The shell's
architecture, security model, build and release steps and known gaps are in the
[desktop app guide](../guides/desktop-app.md).

## Requirements

- **Linux x64:** the `AppImage`. Running it directly needs FUSE 2 (`libfuse2`); without it, run it
  with `APPIMAGE_EXTRACT_AND_RUN=1` or extract it once and run its `AppRun` (see [Install](#install)).
- **macOS arm64 (Apple silicon):** the `.dmg` or `.zip` build. Intel Macs are not built.
- **Windows x64:** the per-user NSIS setup `.exe`. WebView2 is downloaded during setup if it is
  missing.
- **Disk:** at least 1 GB free in the server folder; the optional search model adds about 127 MB.
- **Model provider (optional at first):** an OpenAI-compatible endpoint with its base URL, model
  name and API key, so the agent can answer. You can configure it later.
- **Internet (optional at first):** needed to download the search model during setup and WebView2
  on Windows if missing; if you skip the search model, knowledge-base and product search stay off
  until the model is installed.
- **WhatsApp GIFs (optional):** the local server extracts the first frame of a WhatsApp GIF with an
  `ffmpeg` binary already installed on the computer (`/usr/bin`, `/usr/local/bin` or
  `/opt/homebrew/bin`); it is not bundled. Without it, GIFs keep the video notice.

## Install

### Linux

Download `POP-Harness-Desktop-<version>-linux-x86_64.AppImage`, make it executable and run it:

```bash
chmod +x POP-Harness-Desktop-<version>-linux-x86_64.AppImage
./POP-Harness-Desktop-<version>-linux-x86_64.AppImage
```

If the app does not start because FUSE is missing, run it with
`APPIMAGE_EXTRACT_AND_RUN=1 ./POP-Harness-Desktop-<version>-linux-x86_64.AppImage`, or extract it
once and run the launcher:

```bash
./POP-Harness-Desktop-<version>-linux-x86_64.AppImage --appimage-extract
./squashfs-root/AppRun
```

To add the app to the GNOME app grid and application menu, run the installer from a clone of the
repository:

```bash
bash desktop/scripts/install-appimage.sh ~/Downloads/POP-Harness-Desktop-<version>-linux-x86_64.AppImage
```

The installer copies the AppImage to `~/Applications/pop-harness.AppImage`, writes
`~/.local/share/applications/pop-harness.desktop` (or under `$XDG_DATA_HOME`), installs the
256×256 and 512×512 icons under `~/.local/share/icons/hicolor/` and refreshes the desktop database
and icon cache, so the app appears with its icon in the grid. Remove exactly those files with:

```bash
bash desktop/scripts/install-appimage.sh ~/Applications/pop-harness.AppImage --uninstall
```

Do not start the app with `--no-sandbox`.

### macOS (Apple silicon)

Open the `.dmg` (or unzip the `.zip`) and copy **POP Harness** to **Applications**. The build is
signed ad-hoc, not notarized, so Gatekeeper blocks the first launch. Allow it in **System Settings
→ Privacy & Security → Open Anyway**, or remove the quarantine flag from Terminal:

```bash
xattr -dr com.apple.quarantine "/Applications/POP Harness.app"
```

### Windows x64

Run `POP-Harness-Desktop-<version>-windows-x64-setup.exe` and choose an installation folder; the
installer is per-user and needs no administrator rights. If WebView2 is not installed, setup
downloads it (internet needed). If SmartScreen shows "Windows protected your PC", choose
**More info → Run anyway**. The build is not code-signed yet.

### Verify the download (optional)

The unified GitHub Release ships a combined `SHA256SUMS`, its `SHA256SUMS.asc` and one detached
`.asc` per asset next to the four desktop files. With the downloaded files and those signature files
in one folder, and the public key from
[`keys/pop-harness-release-signing.asc`](../../keys/pop-harness-release-signing.asc) in the
repository root:

```bash
gpg --import keys/pop-harness-release-signing.asc
gpg --verify SHA256SUMS.asc SHA256SUMS
sha256sum --ignore-missing -c SHA256SUMS
```

`gpg --verify` prints `Good signature` and `sha256sum` reports `OK` for each downloaded file. Each
asset also verifies on its own with `gpg --verify <asset>.asc <asset>`; see
[Release signing](../guides/desktop-app.md#release-signing) for the key fingerprint and details.

## Upgrading from 0.3

Uninstall 0.3 before installing 0.4:

- **Linux:** remove the 0.3 AppImage and, if installed with an app-grid entry, its desktop entry
  from `~/.local/share/applications` and its icons from `~/.local/share/icons/hicolor/`.
- **macOS:** quit 0.3, turn off **Start at login** if it was on, move the 0.3 app to the Trash and
  remove its LoginAgent if present.
- **Windows:** uninstall **POP Harness** from **Settings → Apps**; the old and new versions share
  the name and Start-menu shortcut, so side-by-side installation is not supported.

**Local-server data from 0.3 is not migrated.** 0.3 data stays where it was (`~/.config/POP
Harness` and `~/.local/share/pop-harness/server` on Linux, `~/Library/Application Support/POP
Harness` on macOS, `%APPDATA%\POP Harness` and `%LOCALAPPDATA%\POP Harness\server` on Windows) and
is not read by 0.4. 0.4 refuses 0.3 secrets (`legacy_safe_storage`) and leaves the old file
untouched. Start a new local setup in 0.4; to keep data from 0.3, export a backup before
uninstalling (see [Back up and restore](#back-up-and-restore)). **Remote-server users reconnect
once:** the saved address and session are not carried over, so enter the server address and sign
in again. Details are under [Upgrade from 0.3](../guides/desktop-app.md#upgrade-from-03).

## First launch: choose how to run the server

The first launch on a clean profile shows a choice page:

- **Use this computer as the server** (recommended) opens the local setup wizard. The app creates a
  server folder on this computer, writes `poph.toml`, starts the bundled `poph serve` process bound
  to `127.0.0.1`, creates your organization and signs the Console in automatically. No terminal is
  needed.
- **Connect to an existing server** opens the address page. Enter a host, `host:port` or a full
  `http(s)` origin; the app checks `/healthz` and `/admin/v1/ui-config`, then loads that server's
  Console, where you sign in with its access token (or the external identity it is configured with).

An existing installation with a saved remote server keeps opening that server after an in-place
update of 0.4; the settings file migrates schema 1 to schema 2 without losing the saved address.
Use **Server → Change server…** to reach the choice page later.

### The local setup wizard

1. **System check** (automatic): operating system, free disk space (at least 1 GB where the
   platform reports it), a free loopback port (7480 preferred, or the first free port in
   7481–7499, skipping reserved development ports), write access to the server folder and that the
   bundled `poph` binary runs.
2. **Your organization**: organization name (default "My organization") and Console language
   (English or Brazilian Portuguese).
3. **AI model**: provider address, model name and API key. **Test connection** calls
   `GET {url_base}/models` with a 5-second timeout and sends no completion; **Configure later**
   skips the provider (the server and the Console still work, the agent cannot answer yet).
4. **Knowledge search**: download the search model now (about 127 MB) or set it up later. Without
   it the server runs, but knowledge-base and product search stay off.
5. **Installing**: creates the data and log folders, writes the configuration, initializes the
   database, downloads the search model, starts the server and creates the organization. A failed
   step shows its error and **Try again** resumes from that step; **Cancel** stops the current step
   and keeps the completed steps in `state.json`, so the next setup resumes from the first
   unfinished step.
6. **Done**: shows the local address, a **Start POP Harness when I sign in** checkbox (on by
   default) and **Open Console**, which loads the Console signed in.

## What the local server is and is not

- **Loopback only.** It listens on `127.0.0.1` and nowhere else; other computers cannot reach it.
- **Runs while the app runs.** The server is a child process of the desktop app. With **Keep running
  when the window is closed** enabled on the Local server page, closing the window hides the app to
  the tray (where the desktop provides one; the menu offers **Open**, **Local server…** and
  **Quit**). On macOS the Dock icon reopens the window; launching the app again focuses the
  existing window. **Quit** stops the local server gracefully.
- **Start at login** launches the app hidden with `--background` at sign-in: the local server
  starts without showing the window. On Linux the app writes an XDG autostart entry under
  `~/.config/autostart`; on macOS it writes a LaunchAgent under `~/Library/LaunchAgents`; on
  Windows it writes the `HKCU\Software\Microsoft\Windows\CurrentVersion\Run` value.
- **Not an OS service.** There is no daemon that keeps serving without the app or before you sign
  in.
- **Not included in this version:** WhatsApp through EvolutionAPI, Matrix, Jev, flows or the
  calendar services on the local server; LAN or Internet exposure, TLS, a reverse proxy or firewall
  rules; email/password accounts (the local server uses token mode and the app signs the Console
  in for it); multiple local servers; auto-update; a backup or restore screen.

## Data, logs and settings

Folders follow the app identifier `io.github.vallewillian-source.popharness` (`<id>` below). They
are separate from 0.3.

| OS | Server folder | App settings (`settings.json`) |
| --- | --- | --- |
| Linux | `$XDG_DATA_HOME/<id>/server`, default `~/.local/share/<id>/server` | `$XDG_CONFIG_HOME/<id>/settings.json`, default `~/.config/<id>/settings.json` |
| macOS | `~/Library/Application Support/<id>/server` | `~/Library/Application Support/<id>/settings.json` |
| Windows | `%LOCALAPPDATA%\<id>\server` | `%APPDATA%\<id>\settings.json` |

Inside the server folder:

| Item | Content |
| --- | --- |
| `poph.toml` | Server configuration: `127.0.0.1`, the chosen port, the `data` folder, the provider URL and model (no API key), `[auth] mode = "token"`, disk media, the Console language and the hash-only global token entry. Mode `0600`. |
| `secrets.bin` | The secrets: `POPH_CIPHER_KEY`, the model API key and the local access token. Encrypted with the OS keyring (Keychain on macOS, Credential Manager on Windows, Secret Service on Linux) through the `secret_service` backend when available; otherwise stored with owner-only `0600` permissions (`"backend": "file_0600"`). |
| `state.json` | Server status, port, version, last error and completed setup steps. Mode `0600`. |
| `data/` | `harness.db`, `rag.db`, `blobs/`, `models/` (search model) and `avatars/`. |
| `logs/poph.log` | Server output with secrets redacted, rotated at 10 MB; three files: `poph.log`, `poph.log.1`, `poph.log.2`. |

The Local server page has **Open data folder** and **Open logs folder** buttons. For tests and
side-by-side runs, `--pop-user-data=<dir>` overrides the app data folder and
`--pop-server-data=<dir>` overrides the server folder; the normal app uses the paths above.
`settings.json` stores the server mode, the saved remote address, the window state and the local
preferences (`startAtLogin`, `keepRunning`).

## Back up and restore

The app has no backup screen. Use the bundled `poph` binary against the same server folder, with
the server stopped (quit the app first) so nothing writes to the database while the backup runs.

Find the bundled `poph`:

- **Linux AppImage:** extract it once and run the binary inside:
  ```bash
  ./POP-Harness-Desktop-<version>-linux-x86_64.AppImage --appimage-extract
  "./squashfs-root/usr/lib/POP Harness/server/poph" --version
  ```
  An unpacked `--dir` build keeps the binary at `resources/server/poph`.
- **macOS:** `/Applications/POP Harness.app/Contents/Resources/server/poph`
- **Windows:** `server\poph.exe` inside the installation folder chosen during setup.

List the organization slug, export it and optionally restore it (use the server folder from the
table above):

```bash
POPH="<path to bundled poph>"
CONFIG="<server folder>/poph.toml"
"$POPH" --config "$CONFIG" --offline org list
"$POPH" --config "$CONFIG" --offline backup export <org-slug> --out <file> --with-conversations
"$POPH" --config "$CONFIG" --offline backup import <file>
```

The file carries the organization configuration, agents and instructions, knowledge base, file
library with the attachment bytes and, with `--with-conversations`, the conversations and turns. It
never includes admin tokens, audit records or integration secrets; without `--with-conversations`
it has no conversations. Use `--overwrite` only to replace what already exists. Details and
conflict rules are in the
[backup and restore runbook](../guides/operations/backup-and-restore.md) and the
[backup format](../reference/backup-format.md).

To install the search model later (quit the app first; the download needs internet):

```bash
"$POPH" --config "$CONFIG" model install
```

## Switch between the local server and a remote server

- **Use a remote server instead.** **Server → Change server…** opens the choice page; choose
  **Connect to an existing server** and enter the remote address (if the local server is running,
  the app stops it first). From the Local server page, **Use a remote server instead** opens a
  **Stop the local server?** dialog that explains the local server will stop and its data will be
  kept; **Stop** confirms and opens the address page.
- **Back to the local server.** Choose **Server → Change server…** and **Use this computer as the
  server**, or open **Server → Local server…** and choose **Start**. When the local server is
  already configured it starts and opens the Console without reinstalling; if setup was never
  finished, the wizard resumes from the first unfinished step.
- Switching never deletes the local server's data; the server folder stays on this computer.

## Troubleshooting

- **Port already in use.** The local server prefers port 7480 and picks the first free port in
  7481–7499, skipping the ports of the local development stack. If no candidate is free, the setup
  check marks the port as failed ("Already in use by another app") and a start fails with "Server
  failed to start". Close the program holding the port, then choose **Try again** or **Start** on
  the Local server page. The chosen port is saved in `poph.toml`.
- **No OS keyring (secrets fallback).** On Linux without a keyring service, or whenever the OS
  keyring is unavailable, setup still completes and writes `secrets.bin` with owner-only `0600`
  permissions and no OS encryption (`"backend": "file_0600"` in the file). Protect your user
  account and do not copy `secrets.bin`; install and unlock a keyring (libsecret or KWallet) to
  encrypt it.
- **Search model download failed.** The Installing screen pauses at "Download search model (~127
  MB)" with the error details; **Try again** resumes from that step. If you chose **Set up later**,
  run `model install` with the bundled `poph` when you want search (see above); until then the
  server and Console work and knowledge-base and product search are off.
- **SmartScreen or Gatekeeper warnings.** The app is not notarized on macOS and not code-signed on
  Windows. Use **System Settings → Privacy & Security → Open Anyway** or `xattr` on macOS, and
  **More info → Run anyway** on Windows; see [Install](#install).
- **The window disappeared after closing it.** With **Keep running when the window is closed** on,
  closing the window hides the app to the tray while the local server keeps running. Reopen it from
  the tray (or launch the app again) and choose **Quit** to stop the local server.
- **The offline page appears.** The app could not reach the server at the saved address; while the
  page is visible the app retries every 10 seconds. With the local server selected, **Local
  server…** on the offline page opens the Local server page to start or restart the server; with a
  remote server, check the address and choose **Try again** or **Change server**.
- **Disk space or permissions.** Setup needs at least 1 GB free in the server folder and a writable
  folder; free space or fix permissions and choose **Try again**.
- **Notifications.** The desktop app shows native notifications through the operating system. On
  Linux this needs a notification service; on macOS allow notifications in **System Settings →
  Notifications**; on Windows toasts match the Start-menu shortcut. See the
  [desktop app guide](../guides/desktop-app.md#sessions-and-notifications) for platform details.

## Uninstall

Quit the app first so the local server stops. Deleting the server folder removes the databases,
knowledge base and settings for good; export a backup first if you need one.

- **Linux:** remove the AppImage file (or run `desktop/scripts/install-appimage.sh
  ~/Applications/pop-harness.AppImage --uninstall`), then delete the app settings folder
  (`~/.config/<id>`) and server folder (`~/.local/share/<id>/server`), and if **Start at login**
  was on, `~/.config/autostart/pop-harness.desktop`.
- **macOS:** quit, turn off **Start at login** if it is on, move `/Applications/POP Harness.app` to
  the Trash, and delete `~/Library/Application Support/<id>` (`settings.json` and the whole `server`
  folder) plus `~/Library/LaunchAgents/<id>.plist` if present.
- **Windows:** uninstall **POP Harness** from **Settings → Apps**, then delete the settings folder
  `%APPDATA%\<id>` and the server folder `%LOCALAPPDATA%\<id>`. Turn off the start-up entry if it
  remains in **Settings → Apps → Startup**.

## Limitations

- The local server is reachable only from this computer and runs while the app runs; there is no OS
  service, LAN access, TLS, auto-update or paid signing certificate.
- The local-server build ships only for Linux x64, macOS arm64 and Windows x64.
- Backup, restore and removing local data are manual/CLI operations; the app has no backup or reset
  screen.
- The PDF/Office extractor applies its memory cap on Linux, a best-effort cap on macOS and none on
  Windows; its time and output limits apply on all three.
- On Linux, cookies are unencrypted and the web-process sandbox is off by default; see the
  [known gaps](../guides/desktop-app.md#known-gaps-and-limitations) in the desktop app guide.
- macOS and Windows builds are verified by automated checks on GitHub runners only; no one has
  tested them by hand. The builds are ad-hoc signed (macOS) or unsigned (Windows), so the system
  warnings described under [Install](#install) apply.
