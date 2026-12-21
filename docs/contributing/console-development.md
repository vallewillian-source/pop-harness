# Console development

Maintainer rules for the Console code: the API layer, session and tests, the build and test
configuration, the OpenAPI client and internationalization, plus where the Console differs from
[`console/UX_SPEC.md`](../../console/UX_SPEC.md). The operator reference for the screens themselves is
[Console](../reference/console.md).

## Rules of the API layer, session and tests

Rules that used to be in the comments of `console/src/api`, `console/src/session`, `console/src/i18n`,
`console/src/App.tsx` and `console/src/testing`. They apply to whoever changes those layers.

**Contract and transport**
- The types of the routes come from the generated OpenAPI (`console/src/api/schema.d.ts`, by `console/gen-api.sh`). The
 hand-written types mirror only what the screen reads; responses that the contract publishes as `unknown` are read
 with field-by-field checking.
- Every API error becomes `ApiError` (status, stable code, message and details). Whoever decides what the operator sees
 is the code, never the text of the message.
- A `401` in an open session triggers the expiration notice once and goes back to the login. Calls that validate a
 freshly typed token switch that effect off, so that the error appears on the login screen.
- File download uses neither `<img src>` nor `<a href>`: the route requires the `Authorization` header. The bytes come
 out through `fetch` with the token. Image preview goes as `data:` because the CSP allows `img-src 'self' data:`, not
 `blob:`.
- Event stream of the test chat: a frame split between two network pieces waits for the blank line that closes it;
 comments and `ping` do not become turn events; aborting the read ends the turn in the server.

**Concurrency and deletion**
- A change uses `If-Match` with the version read before. `412` means that someone else saved first: whoever calls
 rereads and keeps what the operator typed. Without the header, the server answers `428`.
- `force` confirms the deletion of something with content (organisation, category, product). Without it the API answers
 `409` and the screen shows the message as it came. Deleting a knowledge group requires `force=true` always.
- Creation with an empty description or slug does not send the field; the server derives the slug from the name.

**Listings and pagination**
- The listings paginate by cursor. Some routes refuse `limit` (products and categories on specific routes): in those
 cases the screen paginates without it.
- The first page of the simple lists has a cap of 200 items; the screen does not paginate those lists yet.

**Session and language**
- The token lives in the memory of the tab and in `sessionStorage`; it never goes to `localStorage`. Closing the tab
 ends the session.
- The administrative token prefix says the scope: `pophg_` is global and `poph_` is org. Without a recognised prefix
 (external identity token), the scope comes from the validation response: more than one organization means global
 scope; one or none means org scope.
- The last opened organization goes in the URL; the `/login` route stays outside the authenticated shell and
 `/orgs/:orgId/agents/:agentId` opens the Instructions tab.
- The language stays in `localStorage` (key `poph-console.locale`), with default `en-US`. Text that comes from the server
 is not translated.
- At entry, the order of the CSS matters: the styles of SofaUI come first and the app CSS after.

**Rules per screen**
- Backup: `409 import_overwrites` writes nothing; the screen shows what would be updated and offers to authorise.
 Technical table names gain an operator name only for the known tables.
- Integrations: the secret never leaves the API (only whether it exists and which names were filled is known). The
 connection states of Evolution (`open`, `connecting`, `close`) become `connected`, `awaiting_scan` and `disconnected`.
 With no QR to show, the response brings `qrcode: null`.
- Instructions: the stored format is the structured one; the server composes the markdown. A tool name outside the V1
 list is refused (400). The normalisation discards unknown keys, because the contract is closed.
- Model and Jev: the write goes only through the `PATCH` of the agent with `If-Match`. The `jev_json` preserves the keys
 the screen does not edit. The factory gates G3, G5 and G8 stay on; the server configuration may change that and the
 screen does not read it. A switch off (`active: false`) leaves every gate without effect. Empty temperature and maximum
 output inherit the server default when the agent does not have a value yet.
- Routing: `reason-N` points at the row of the list (N starts at 0). Keys of `jev_json` outside `handoff_situations`
 come back as they were read.
- Why of the turn: it reads only what the turn recorded; a missing field becomes `null` or an empty list, never an
 invented number. Zero cost is not a measured cost: the turn does not calculate cost yet.
- Matrix: repeating the space creation does not create a second one; turning it off deletes nothing in Element.
- Operation: `/healthz` with `503` and a body means the server is up with a database problem. The reload of the cluster
 map requires a global token; an organisation token receives `403`.

**Tests**
- The DOM cleanup between tests is explicit (`testing/setup.ts`), because the Vitest globals are off.
- The wait ceiling of the asynchronous searches is 5 s, because the screens chain searches and the suite runs in
 parallel.
- `scrollIntoView` does not exist in jsdom; the setup swaps it for a no-op.
- The `testing/modal.ts` helper waits for the state of the dialogue (open and with the focus inside it), not for a fixed
 time.

## Rules of the build and test configuration

Rules that used to be in the comments of `console/vite.config.ts`, `console/vitest.config.ts` and
`console/pnpm-workspace.yaml`.

- The Console is served by the `poph serve` binary itself, at `/`. In development, Vite proxies the API to the
 local server, so that the origin is the same as the embedded build.
- The binary embeds the files and serves the root `/`. The bundle path is absolute, so as not to break on a deep route
 (`/orgs/<id>`).
- SofaUI declares `react` and `react-dom` as peers: the configuration deduplicates the two, so that there is a single
 copy at runtime.
- The component tests run in jsdom. The SofaUI CSS is imported by the components; Vitest treats it as an empty module,
 and the test looks only at behaviour and accessibility (role, label, keyboard).
- Modern pnpm only runs a dependency build script with explicit authorisation. Today the only one that needs that is
 `esbuild` (native binary of Vite), allowed in `allowBuilds`.

**Build pipeline.**

1. `pnpm build` runs `tsc --noEmit` and `vite build`, producing `console/dist` with HTML, JS, CSS
 and the fonts copied from `public/res`.
2. `crates/poph-server/build.rs` reads the existing bundle without running Node or pnpm. It generates
 `OUT_DIR/console_embedded.rs` with `HAS_BUNDLE = true` and a `FILES` table containing each asset's
 relative path, MIME type and bytes. The script sorts entries by relative path for reproducible
 output and uses `include_bytes!` to embed the assets in the binary.
3. `poph serve` serves the embedded Console at `/`.

When `console/dist` is absent or empty, an offline or API-only build still compiles. The generated
table has `HAS_BUNDLE = false` and a single `index.html` entry. At `/`, the embedded fallback page
explains how to build the Console. The administrative API and the health, metrics and webhook routes
work in either mode.

**Decisions recorded for the build.**

1. **pnpm**, like the rest of the monorepo, with its own `console/package.json` (outside the workspace of
 `apps/frontend`, which has its own).
2. **SofaUI from the public npm registry through an alias:** `console/package.json` maps the design-system
 package to its public npm package, so the Console builds outside the monorepo without a private registry or
 token; it started as a local folder (`file:../../frontend/packages/sofa-ui`) in the monorepo. No copy of a
 component in the Console.
3. **Fonts copied** to `console/public/res/fonts` (12 WOFF2 files, 232 KB). The CSS of SofaUI uses the absolute path
 `/res/fonts/...` and the library was not changed; copying leaves the bundle and the binary self-sufficient,
 without depending on `apps/frontend` at build time.
4. **Embed without a new dependency**: `build.rs` + `include_bytes!` instead of `rust-embed`, because the Rust build
 continues without Node and without network.
5. **Explicit chaining**, not automatic: `cargo build` does not call `pnpm`. Whoever wants the Console in the binary runs
 the Console build before — the CI does that when `node_modules` exists.
6. **Component test with Vitest + Testing Library + jsdom**, all in `devDependencies` of
 `console/package.json` and in the versioned `pnpm-lock.yaml`. No global system package: `pnpm install` in `console/`
 is the only step that asks for the network.

## OpenAPI client

`console/src/api/schema.d.ts` is **generated**, never edited by hand:

```bash
cd apps/pop-harness && bash console/gen-api.sh # do `poph openapi`
bash console/gen-api.sh --url http://127.0.0.1:7480
```

`console/scripts/verify-api.sh` regenerates it in a temporary folder and compares it with the versioned file — it is the
"client up to date" check of `scripts/ci.sh`. With `console/node_modules` installed it runs **offline**; without it, it
declares itself skipped so that the CI of a clean clone does not depend on the network.

## Internationalization (i18n)

The Console ships two interface languages: `en-US` (default) and `pt-BR`. Only the Console is
translated — the Rust server, the CLI, log lines and free-form server messages are English already.

### Where it lives

| Path | Role |
|---|---|
| `console/src/i18n/types.ts` | `Locale`, `TranslationParams`, `I18n` and the formatter signatures |
| `console/src/i18n/index.ts` | Locale store (`useSyncExternalStore`), `getLocale`, `setLocale`, `translate`, `useI18n`, `useLocale`, `I18nProvider`, `LOCALES` |
| `console/src/i18n/catalog.ts` | Aggregates the 48 domains, builds `flatCatalogs` and the `TranslationKey` type (`domain.name`) |
| `console/src/i18n/format.ts` | `formatDate`, `formatDateTime`, `formatTime`, `formatNumber`, `formatCurrency` on the active locale |
| `console/src/i18n/pt-BR/<domain>.ts` | Source of truth for the keys of a domain |
| `console/src/i18n/en-US/<domain>.ts` | English values, typed as `Record<keyof typeof ptBR<Domain>, string>` |

Domains: `common`, `client`, `shell`, `login`, `orgs`, `navigation`, `agents`, `structure`,
`products`, `operation`, `matrix`, `instructions`, `routing`, `knowledge`, `files`, `modelJev`,
`integrations`, `testChat`, `directoryCompany`, `directoryAccept`, `directoryTeam`.

### Persistence and default

The choice lives in `localStorage["poph-console.locale"]`, read and written inside `try/catch`; a
storage failure is ignored and the Console keeps working in memory. With nothing stored the Console
opens in `en-US`; `navigator.language` is never read. `setLocale()` writes the key, updates
`<html lang>` and `document.title` and notifies subscribers once per change; the document language
and the title are applied again on load.

### Switching at runtime

`LanguageSwitcher` (`console/src/components/LanguageSwitcher.tsx`) renders the `PT | EN` pair and
calls `setLocale`. It sits in `.poph-topbar__actions` (before the shortcuts button) and at the top of
`.poph-login__block`, so the language can be changed before and after login. Every screen
subscribes through `useI18n()` (or `useLocale()`), so the switch re-renders the tree in place:
nothing is reloaded and the route does not change.

### Adding or changing a key

1. Add the key to `console/src/i18n/pt-BR/<domain>.ts`.
2. Add the same key to `console/src/i18n/en-US/<domain>.ts`. Both modules follow the same contract,
 so a missing or extra key fails `tsc`, and `{placeholder}` names must match in both locales.
3. Render it with `t("<domain>.<key>")` from `useI18n()`; parameters go in the second argument
 (`t("shell.agentFooter", { name })`).

`i18n.test.ts` covers the store, interpolation, both locales of the five formatters, per-domain
parity (no orphan, empty or placeholder-mismatched key) and a mounted `Shell` + `Topbar` + `Rail`
that switches language in place.

### Server text is not translated

Free-form text that comes from the API (`message`, `reason`, plugin names, titles declared in an
integration manifest) is rendered exactly as received. Only text owned by the Console goes through
the catalog.

## Deviations from the UX_SPEC

Where the Console differs from [`console/UX_SPEC.md`](../../console/UX_SPEC.md), and why.

### Files and routing

| Spec | What was done | Why |
|---|---|---|
| Transfer reasons in `scope.handoff.reasons` of the instructions (UX_SPEC §3.x, Routing tab) | Written in `jev_json.handoff_situations` of the agent | The engine reads `handoff_situations` (`poph_jev::handoff_situations_from_agent`, called in the turn of `poph-agent`). `scope.handoff.reasons` exists in the contract, but the engine does not read it; writing there would change nothing in the service. |
| Files tab with text extraction and a full SHA-256 column (UX_SPEC) | Type, size and the beginning of the SHA-256 | The API does not return text extraction; the full SHA-256 stays in the detail. |
| Delete file with a generic confirmation | Confirmation by the file name, like the rest of the Console | Same lock as the other deletions; the library has no `force`. |

### Integrations

| Spec | What was done | Why |
|---|---|---|
| Status panel with the number in E.164, webhook latency and "See logs" | Connection state, instance, integration id and the optional number field for pairing | The API does not keep the number of the connected device, webhook latency nor exposes logs; inventing the fields would be worse than saying what is missing. |
| Buttons "Pausar Service" and "Disconnect Instance" | "Pausar" ("pause") is the situation (`active`/`inactive`/`archived`); "Disconnect device" is the new route | Both actions now exist, with names that say the effect. |
| QR modal with a 30 s counter and a digit code | QR with the round, pairing code (when there is a number) and the button "Generate another QR", without a counter | Evolution does not report validity; a 30 s counter would be an invented number. |
| Dynamic manifest form on the screen | Form generated from the plugin manifest, delivered | The form is the plugin's (JSON Schema), without code per integration; a type without a declared plugin remains without a form, and the screen says that instead of inventing fields. |

### Model and Jev

- **Confidence thresholds and margin per gate do not appear on the screen.** The UX_SPEC brings numbers (for example,
 G6 0.80 and G8 0.80, and the default RAG cut 0.70). The code uses fixed thresholds (G1, G4, G5 and G7 at 0.7; G6 at
 0.5; G8 at 0.8) and there is no route that exposes them. The default RAG cut is 0 (`docs/project/decisions.md`). The screen
 shows none of those numbers, so as not to present as the current value what is not.
- **"Provider" is a free text field.** The UX_SPEC speaks of "antigravity2api local". The API accepts any text in the
 agent; the global configuration only accepts `antigravity2api`. The screen shows the hint, without blocking.
- **Ranges.** The ranges of the screen are the ones the database imposes (constraints of the `agents` schema): window 0
 to 8000 ms, top-k 1 to 50, cut 0 to 1, tool rounds 0 to 20, tools per message 0 to 100 and context from 1000.
 Temperature 0 to 2 follows the rule of the global configuration (the database does not impose it). Maximum output
 tokens only requires 1 or more: a choice of this screen, the UX_SPEC brings no range.

### Screens and shell

| Spec | What was done | Why |
|---|---|---|
| Routes `/v1/...` and `POST /v1/auth/verify` | `/admin/v1/...`, validation by `GET /admin/v1/orgs` | The real contract of the server is `/admin/v1` (PRD §8.1) and there is no token verification route; the contract does not change in this round. |
| Editable "endpoint URL" field in the login | Instance address only displayed | The Console is served by the binary itself: the origin is always the one of the instance that delivered it. |
| Scope selector (Global / per org) in the login | Scope derived from the token prefix | The server decides the scope by the token; asking the operator would be asking for a choice they do not control. |
| `401` **and** `403` drop to the login | Only `401` drops; `403` shows the error of the call | `403` is a valid token without scope for that resource — dropping the session would hide the cause. |
| Button "+ Create First Organisation" in the empty state | Implemented together with the organisation CRUD | It was a dependency of the management screen; now that it exists, the empty state leads to the creation through the same form. |
| 240 px sidebar with long labels | 232 px (the 48 px top bar crosses the screen and the menu starts below it), with future items showing "coming soon" on the second line | A truncated label ("Health o…") is noise; the second line preserves the width, and the 232 px measurement is the one of the approved drawing (D1/D2). |
| Category with `slug` and product count in the column | Only name and description | The category API has no `slug` nor product count; the screen does not invent what the contract does not return. |
| Department with a readable `ID` (`dep_general`) | The API id (UUID) is not shown in the list | The contract returns a UUID; the readable identifier does not exist in the server. |
| Category deletion in the dialogue | It exists, with product and agent counts and confirmation with `force` | In the first version the API deleted the products without confirmation; the API started requiring `force`, like the CLI and the organisation. |
| Product deletion with cart items: "Delete anyway" as a button | Extra confirmation (tick box) in the same dialogue, which appears after the `409` with the count | It follows the design of the category deletion. A second delete button would create another destructive path; here the typed name keeps applying. |
| "Real-time" prompt preview | The preview is the markdown of the last saved version, with "Refresh preview" | The server only composes the markdown when it writes (`POST`/`PATCH`); there is no preview route. Reassembling the text on the screen would contradict the rule that the preview comes from the server. |
| `VersionConflictModal` with side-by-side diff, "copy draft" and "forced overwrite" | Banner in the form with the reread and the current version; the draft stays and the operator saves again | The contract has no forced overwrite (`PATCH` requires `If-Match`; `POST` with an existing record is `412`), and there is no diff to show: the stored structured data is not displayed side by side. |
| Agent tabs all functional, with `Alt+1`…`Alt+7` | "Instructions", "Knowledge base", "Files" and "Routing" and "Integrations" enabled; Model/Jev appears disabled | The others have their own sections below; a shortcut to a tab that does not exist would promise what there is not. |
| "Products" tab inside the agent (`#products`) | Products screen in the context of the organisation (`/orgs/:id/products`), with the "Agents that offer it" column in read mode | The catalogue belongs to the organisation: a product has no link with an agent (the agent links categories). In the agent tab, the same list would appear repeated for each agent. The maintainer's decision applies, and it asked for the organisation context. |
| Agent header with "Test chat ↗" | Without the button | Test chat has its own section. |
| `PATCH /v1/orgs/:org/agents/:id/instructions` | `PATCH /admin/v1/orgs/:org/agents/:id/instructions/current` | Real contract (`docs/reference/api.md`). |
| Base: index metrics (indexed chunks, 384d int8, chunker version) | Panel with the state the API allows knowing: "not verified", `index_warning` notice, reindex report | The administrative API exposes no state route nor index count; `poph kb status` reads that **offline**. Showing invented numbers would be worse than saying what is missing. |
| Reindex returns `202` with polling every 2s | Synchronous `POST` with a wait notice and spinner; the report appears on completion | The real contract answers only when the synchronisation ends (`docs/reference/api.md`). |
| Routes `/v1/orgs/:id/knowledge-bases` and `…/items` | `/admin/v1/orgs/:id/knowledge` and `…/knowledge/{group}/items` | Real contract of the server. |
| "1000ch" counter in the editor | Live `N / 1000 characters` counter, validated before and after | The limit exists in the server (`LIMIT_CONTENT_ITEM`), so the number is real. |
