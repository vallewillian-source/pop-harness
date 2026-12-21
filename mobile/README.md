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
`scheme`, `icon`, `android.package` and `ios.bundleIdentifier`. The web
output is `single` (a single-page app with client-side routing).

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
"POP Harness" defaults. Locale resolution is stored choice, then
`ui-config.default_locale`, then `pt-BR` (`src/i18n/`).

## Gates

```sh
bash mobile/scripts/typecheck.sh
bash mobile/scripts/test.sh
node mobile/scripts/check-shared-imports.mjs
pnpm --dir mobile exec expo export --platform web --output-dir "$(mktemp -d)"
pnpm --dir mobile exec expo export --platform android --output-dir "$(mktemp -d)"
```
