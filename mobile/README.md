# POP Harness mobile

One Expo codebase for web and Android. The app reuses Console modules as its
data layer: mobile code imports a closed list of Console files through the
`@console/*` alias, and `scripts/check-shared-imports.mjs` enforces the list.

## Layout

- `app/` — Expo Router file routes. `_layout.tsx` and `index.tsx` are
  placeholders; later tasks add the product routes.
- `src/core/shared.ts` — re-exports of the shared Console modules. This file
  is the bundling proof: the web and Android exports bundle the Console module
  it re-exports, with a single React copy.
- `scripts/typecheck.sh`, `scripts/test.sh` — the mobile gates.
- `scripts/check-shared-imports.mjs` — the shared-import guard.
- `scripts/serve-web.mjs` — static web serving with an API proxy.

## Setup

```sh
export PATH="$HOME/.cargo/bin:$HOME/.local/bin:$HOME/.local/opt/node-v22.23.2-linux-x64/bin:$PATH"
pnpm --dir mobile install --frozen-lockfile
```

`mobile/.npmrc` sets `node-linker=hoisted` so Metro resolves a flat
`node_modules` tree.

## Product profile

`app.config.ts` defaults to the generic identity "POP Harness". A product
profile can override the static identity by passing its JSON in the
`POPH_MOBILE_PRODUCT` environment variable. Supported keys: `name`, `slug`,
`scheme`, `icon`, `android.package`, `android.adaptiveIcon.foregroundImage`,
`android.adaptiveIcon.backgroundColor`, `ios.bundleIdentifier` and the
optional `brand` block (`brand.symbol`, `brand.lockupDark`,
`brand.lockupLight`). The web
output is `single` (a single-page app with client-side routing).

`brand` declares SVG files (paths resolved like the icon paths): at build
time `app.config.ts` reads each declared file from disk and embeds its text
in `extra.brand`, under only the declared keys. A declared path that does
not exist fails the build with an error naming the missing file. Without a
`brand` block, no `extra`/`brand` key is created and the app keeps the
generic header icon. At runtime `src/platform/brand.ts` reads
`Constants.expoConfig.extra.brand` on web and Android, and
`src/brand/BrandMark.tsx` renders the embedded SVG with `SvgXml`:
`BrandSymbol` (28 dp height by default, transparent, decorative) and
`BrandLockup` (dark lockup on the dark theme, light lockup on the light
theme). Both render nothing when no brand art is embedded, so callers fall
back.

`android.adaptiveIcon` accepts a `foregroundImage` (the transparent
foreground layer of the adaptive icon) and a `backgroundColor`. When the
profile sets either field, `app.config.ts` uses them as given. When the
profile does not set `android.adaptiveIcon`, the previous behavior stands:
the profile `icon` becomes the adaptive-icon foreground, and with no icon
there is no adaptive icon — other products are unaffected. Icon paths in
the profile may be relative to the product directory; build tooling that
copies the profile elsewhere resolves them to absolute paths before passing
the JSON (see the Android bench builder).

The config plugin `./plugins/withBlobProvider` runs for every product: it
adds the `blob_provider_authority` string resource (`<android.package>.blobs`)
and the non-exported `com.facebook.react.modules.blob.BlobProvider` provider
to the generated Android project, so `URL.createObjectURL` works on Android.
Both mods are idempotent: running prebuild twice does not duplicate entries.
Avatar photos do not depend on `URL.createObjectURL`: the shared avatar cache
turns downloaded bytes into a display URL through the platform `imageUrls`
factory, which produces base64 `data:` URLs on native.

## Safe-area edge owners

Each screen surface owns the safe-area insets of its edges exactly once, so
insets are never added twice:

| Surface | Top | Sides | Bottom |
| --- | --- | --- | --- |
| Org screens (inside the shell) | `OrgShell` header | `OrgShell` | tab bar |
| Login, signup and password recovery | `AuthLayout` | `AuthLayout` | `AuthLayout` |
| Org picker and other out-of-shell screens | `Screen` | `Screen` | `Screen` |
| Sheets | `Sheet` | `Sheet` | `Sheet` |

Screens inside the shell receive zero insets, because the shell already
consumed them.

## Shared Console modules

`metro.config.js` watches `../console/src`, resolves modules only from
`mobile/node_modules` (`disableHierarchicalLookup`) and maps `react` and
`react-dom` to the copies installed here, so Console files and mobile files
share one React. The TypeScript `paths` mapping and the Jest
`moduleNameMapper` use the same `@console/*` alias.

The guard walks every import made by `app/` and `src/`, follows the imports
of each shared Console file, and fails when the graph reaches `react-dom`,
`react-router-dom`, `@sofacoding/sofa-ui`, a `.css` file, or a browser global
(`window`, `document`, `navigator`, `localStorage`, `sessionStorage`,
`import.meta`) outside `console/src/platform/`. A shared Console file must
sit in the guard allow-list before mobile code can import it. Runtime product
text in Portuguese lives only in `mobile/src/i18n/pt-BR/`, next to the
Console catalogue exception in the repository language policy.

## Web serving and the API proxy

`scripts/serve-web.mjs` serves a static export (`--dist <dir>`, default
`mobile/dist`) or proxies a running Metro server (`--metro <url>`). Requests
for `/admin`, `/v1`, `/res`, `/healthz`, `/brand-local` and `/_*` paths
(except `/_expo/` assets) go to `--target`, so the web app and the API share
one origin in development. Unknown paths fall back to the SPA entry page.

```sh
pnpm --dir mobile exec expo export --platform web --output-dir dist
node mobile/scripts/serve-web.mjs --dist mobile/dist --target http://127.0.0.1:18491 --port 8082
```

## Platform layer and environment

`src/platform/` holds the web and native implementations of the Console
platform seam (`storage`, `appFocus`, `transport`, `config`); Metro picks
`*.native.ts` on Android/iOS and the plain `.ts` files on web. Native storage
uses AsyncStorage, with `expo-secure-store` behind the session storage slot.
Native transport uses `expo/fetch` for both requests and streamed bodies, and
the API/auth bases come from the `apiBase` (or `backendUrl`) and `authBase`
keys of `expo-constants` `extra` in `app.config.ts`; they default to empty
(same origin) on web. `src/core/init.ts` calls the Console
`configurePlatform` once, and `src/core/uiConfig.tsx` loads
`/admin/v1/ui-config` through the platform fetcher with the generic
"POP Harness" defaults. The platform seam also exposes `imageUrls`: web
creates and revokes `blob:` object URLs, while native encodes image bytes as
base64 `data:` URLs with a no-op revoke (`src/platform/imageDataUrl.ts`).
Locale resolution is stored choice, then `ui-config.default_locale`, then
`pt-BR` (`src/i18n/`).

## End-to-end tests (Playwright)

The web export is tested by a Playwright suite in `playwright/`. It reuses
the Console harness as is: the isolated `poph` stack, the identity, LLM,
Evolution and push stubs, and the Console guards all come from
`../console/playwright/`. Playwright stays out of ci-fast and Actions,
exactly like the Console suite; it runs only through the script below.

Projects are `mobile-dark` and `mobile-light`: a 390×844 mobile viewport
with touch, the Chrome channel, and the `en-US` locale, as in the Console
suite. Global setup boots the isolated stack with the same Console
harness and stubs, with `pop_auth` enabled because the mobile session is
account-mode only, then starts `scripts/serve-web.mjs` in front of it on an ephemeral
port, serving the web export and proxying `/admin`, `/v1`, `/res`,
`/healthz`, `/brand-local` and `/_*` to the harness. Fixtures in
`playwright/fixtures/app.ts` extend the Console fixtures (harness, org,
human login) with `mobileBaseUrl`, `openMobile` and `installAuth`.
`playwright/fixtures/auth-routes.ts` stubs the account endpoints the auth
screens call: `/v1/auth/login`, `/v1/auth/signup`,
`/v1/auth/password/forgot`, `/v1/auth/password/reset`, the MFA challenge
(a login without the expected `totp_code` answers `401 mfa_required`),
refresh, switch-org, reauthenticate and logout, for a single-org user, an
MFA user, or a two-org user. Specs live in `playwright/specs/`; the boot
spec `AUTH-01` checks that the app boots against the brand published by
`/admin/v1/ui-config` and lands on the login route when signed out.

Build the harness binary once (Console bundle first, then a release
build; the script refuses to run with 60 GB or less free on `/`):

```sh
bash mobile/scripts/build-e2e-binary.sh
```

Binaries are stored under `~/.cache/pop-harness-mobile-e2e/bin/<short-sha>/`
(`poph`, `poph-extractor`, `poph-plugin-eco`) and Rust artifacts under
`~/.cache/pa-build/mobile-e2e`. Run the suite with:

```sh
bash mobile/scripts/e2e.sh
bash mobile/scripts/e2e.sh --grep AUTH-01 --project mobile-dark
bash mobile/scripts/e2e.sh --spec playwright/specs/boot.spec.ts
```

`e2e.sh` resolves the binary from `--binary`, else `POPH_E2E_BINARY`,
else the newest `~/.cache/pop-harness-mobile-e2e/bin/*/poph`. It builds
the web export into the run directory (set `POPH_MOBILE_DIST` to reuse an
export), starts the isolated harness, and runs Playwright. Because the
suite imports the Console fixtures, both trees must load one single
`@playwright/test` copy: `e2e.sh` links the gitignored
`console/playwright/node_modules/@playwright/test` to the mobile copy
before running, and refuses a conflicting entry there.

### Personal WhatsApp lines in Interno

Interno merges team conversations with conversations from the signed-in
actor's own WhatsApp lines, newest first (ties broken by conversation id).
Personal rows reuse the Atendimentos row: contact photo, name, preview,
time, unread badge and a "WhatsApp of {name}" label, where the name is
resolved from the session owner, then known Interno members, then the
org people list. A message typed on the phone shows as "Via device: …"
in the preview and moves the row up without duplicating it.

Personal conversations count under "All" and "Unread", never under
"Direct" or "Groups"; search matches the contact name, the formatted
number and the bare digits. The Interno tab badge adds personal unread
conversations to team unread; Atendimentos only queries company lines,
so a conversation never appears in both lists. New personal messages
refresh the list live (one debounced reload per burst), and reconnects
refresh it too. The personal query is the last 200 conversations with
`line=personal` and `line_owner=me`; when it fails, rows already on
screen stay and an empty screen shows the retry state.

Tapping a personal row opens `/orgs/:org/internal/line/:id` with the
standard conversation screen, Interno stays the active tab (Details
included, and back returns to the conversation). Replies use the usual
send path: the server picks the conversation's channel and adds no
`*[Name]*:` header. An old `/orgs/:org/inbox/:id` link to a personal
conversation redirects (replace) to the internal line route. Nobody
sees another member's personal line in the list; the app never decides
permission itself.

Proof: `playwright/specs/personal-lines.spec.ts` (PLM-01 to PLM-07)
runs against the isolated harness with channel `w3` of actor `a`:

```sh
bash mobile/scripts/e2e.sh --spec playwright/specs/personal-lines.spec.ts
```

PLM-07 captures the mixed list and conversation in pt-BR and en-US at
390×844 and 320×640; set `WPM04_CAPTURE_DIR` to write the PNG files
there instead of the run output directory.

Isolation rules, inherited from the Console harness and its guards:
output never goes under `~/.cache/poph-local-stack`, and the runner
refuses that path for the binary, the output directory and the web
export. Ports are ephemeral and never 18491, 8098 or 8110. Each run
writes an `isolation.json` report comparing the local stack cache and
the 18491 health probe before and after; `e2e.sh` fails when the report
is missing or shows a change. The harness uses stubs only: no real
WhatsApp message or e-mail leaves the machine. Type-check the suite
with `pnpm --dir mobile exec tsc --noEmit -p playwright/tsconfig.json`.

## Gates

```sh
bash mobile/scripts/typecheck.sh
bash mobile/scripts/test.sh
node mobile/scripts/check-shared-imports.mjs
pnpm --dir mobile exec expo export --platform web --output-dir "$(mktemp -d)"
pnpm --dir mobile exec expo export --platform android --output-dir "$(mktemp -d)"
```
