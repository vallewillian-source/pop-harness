# Console notifications: browser matrix and manual test

The Console notifies operators about queue, assignment and internal-chat events through Web Push in a browser,
a page-level `Notification` while the tab is open, or the native desktop notification bridge in the Tauri desktop app.
The behaviour and the settings dialog are described in
[Console reference](../reference/console.md#pwa-web-push-and-notifications); the desktop bridge is described in
[the desktop app guide](desktop-app.md#sessions-and-notifications).

This guide lists the supported browsers and platforms, what each one needs, and the manual steps to verify
notifications on a local installation. The automated coverage is the `@notifications` Playwright suite
(`NOT-01`..`NOT-10`), described in the [Console E2E guide](../contributing/tests/console-e2e.md).

## Browser and platform matrix

| Browser or platform | Transport | Requirements and expected behaviour |
| --- | --- | --- |
| Chrome (Linux) | Web Push through Google FCM | Steps 1–6 below. A focus-visible Console window shows then closes the notification; the chime plays instead. |
| Firefox (Linux) | Web Push through Mozilla autopush | Steps 1–6. The permission request must be called synchronously in the click gesture, so the prompt appears on the first click. A private window has no push service: the dialog shows the `page-only` state ("works while the Console is open") and background notifications work only while the tab stays open. |
| Zen (Flatpak, Linux) | Web Push through Mozilla autopush | Same as Firefox. If no system notification appears, allow notifications for the Flatpak application in the desktop settings. |
| Brave | Web Push through Google FCM | With **Use Google services for push messaging** off (`brave://settings/privacy`), enabling shows the Brave guidance and the `page-only` state ("works while the Console is open"). Turn the option on, reload the Console, and repeat steps 1–3 to get background push. |
| Safari (macOS 13+, Safari 16.4+) | Web Push through Apple push | Requires a secure connection to the Console: `https://` for any non-loopback address, or `localhost` on the same machine. Steps 1–6; if the browser blocks the prompt, allow the site in Safari ▸ Settings ▸ Websites ▸ Notifications. A focused visible Console window shows then closes the notification, and a test push always stays visible. |
| Any browser at `http://<LAN-IP>:18491` | none (insecure context) | Notifications require a secure context. The prompt does not appear; the settings dialog shows "Not a secure address" and the guidance to open the Console at an `https://` or `localhost` address. |
| Desktop app, Linux AppImage | Native notification through the Tauri desktop bridge (freedesktop D-Bus service) | The remote Console does not use Web Push. Open the app, account menu → Notifications: the state is "On in this app" and the switch is "Notifications in this app". A test notification is a native notification; minimized or unfocused, an inbound message or assignment shows one native notification and clicking it restores the window on the conversation. Needs the desktop notification service and a session bus. |
| Desktop app, macOS arm64 | Native Notification Center notification through the Tauri desktop bridge | The app is ad-hoc signed, not notarized; allow notifications in **System Settings ▸ Notifications** on the first notification or adjust it afterwards. An unsigned bundle can fail to register with Notification Center. Clicks use the app run loop. Repeat the Linux desktop steps. |
| Desktop app, Windows x64 | Native Windows toast through the Tauri desktop bridge | Install with the NSIS setup; the Start-menu shortcut carries the application id used for the toast's AppUserModelID, so toasts match the app. Foreground focus rules may limit activation from a background app. Repeat the Linux desktop steps. |
| iOS / iPadOS Safari | Web Push only for an installed Home Screen web app | Web push works only when the Console is added to the Home Screen and opened from there on iOS 16.4 or newer. In a regular tab the dialog shows the guidance to add the Console to the Home Screen first. |

The notification payload carries the department and the channel only; the customer name and the message text never
enter a notification. The title and body are localized in the Console from the `pwa.*` catalogue, and the server
payload keeps an English fallback.

## Manual test steps

Preparation: open the Console at `http://127.0.0.1:18491` on the Linux host (loopback is a secure context) in the
browser you are testing. Use a second account or a test WhatsApp number to generate an inbound message or an
assignment to you. Start from an account and organization that has no notification preference yet (clear the
`poph-console.notifications.<org>` entry in the browser storage, or use a fresh profile).

For each browser:

1. Open the Inbox. The compact prompt appears (the floating card above the account area on desktop, the inline
   strip at the top of the list on a narrow viewport). Choose **Enable**; the browser asks for permission
   synchronously from the click and, after **Allow**, the prompt disappears and the account menu shows
   **Notifications: Active**.
2. Open the account menu → **Notifications**. The dialog shows "On for this device" (or "On in this app" in the
   desktop app) and the device switch is on. Choose **Send test notification**; a system notification appears and
   the dialog reports "Test notification sent.".
3. Minimize or move to another window and generate an inbound message for your account. Exactly one notification
   appears, in the Console language, with the department and the channel. Click it: the Console focuses and opens
   the conversation.
4. Keep the Console focused and visible and generate another inbound message (or assignment). Only the chime
   plays; no OS notification appears and the list, unread counter and title update.
5. Open the account menu → **Notifications** and turn **Notifications on this device** off. The state becomes
   "Off", only this organization's server row is removed (another organization's row for the same browser
   endpoint stays), and the browser-level push subscription is not unsubscribed.
6. Sign out from the account menu. The current actor's subscription row for the organization is removed, so
   signing in again on the same device as another actor does not inherit the previous actor's notifications.

For the desktop app, replace steps 1 and 2 with the account menu → Notifications dialog: the state reads "On in
this app" and the test notification is native. Steps 3–6 apply with a native notification shown when the window is
minimized or unfocused.

For the Brave failure path, turn **Use Google services for push messaging** off first: step 1 shows the Brave
guidance and the state "On while the Console is open" (`page-only`); notifications then arrive only while the
Console tab is open, until the setting is enabled again and the Console reloaded.

For the insecure-address path, open the Console through a non-loopback `http://` address (for example
`http://192.168.x.x:18491`): no prompt appears and the dialog shows "Not a secure address" with the guidance to
open the Console through a secure address.
