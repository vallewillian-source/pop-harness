# POP Harness web Console

Administrative Console of POP Harness: an SPA in React + TypeScript, served **by the `poph serve` binary itself**
at the root `/`. Unlike POP Atende, there is no customer screen here: it is an internal tool for management and
operation (PRD §10, UX_SPEC in `console/UX_SPEC.md`).

This page describes what exists today (HR-38 to HR-44d) and how the Console enters the binary.

## Running it

Prerequisite: Node >= 22 and `pnpm` (the monorepo uses pnpm; the Console stays outside the workspace of
`apps/frontend`, with its own `package.json`).

```bash
cd apps/pop-harness/console
pnpm install          # the only step that needs the network
pnpm dev              # http://127.0.0.1:5199, with a proxy to the API at 127.0.0.1:7480
```

In development Vite proxies `/admin`, `/healthz` and `/metrics` to the local `poph serve`, so the origin is the
same as the embedded build and there is no CORS anywhere.

For the Console inside the binary:

```bash
cd apps/pop-harness/console && pnpm build          # gera console/dist
cd apps/pop-harness && cargo build -p poph         # build.rs embeds dist in the binary
./target/debug/poph serve                          # Console em http://127.0.0.1:7480/
```

### Build pipeline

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

## Route service

| Path | Who answers |
|---|---|
| `/admin/v1/...` | administrative API (JSON, always) |
| `/healthz`, `/metrics`, `/openapi.json`, `/admin/v1/openapi.json` | server |
| `/webhook/evolution/...` | WhatsApp intake (Evolution) |
| `/assets/...`, `/res/fonts/...` | bundle files — `Cache-Control: immutable` (they have a hash in the name) |
| any other route (`/`, `/login`, `/orgs`, `/orgs/<id>`) | `index.html` of the Console, without cache |

Rules that the server guarantees (proven in `crates/poph-server/tests/console.rs`):

- the server routes never fall into the Console — including a nonexistent route inside `/admin/v1`, which remains a
  JSON `not_found` error with the path;
- a path that looks like a file (`/assets/missing.js`) and does not exist returns a **JSON 404**, never HTML in
  place of an asset (otherwise the browser gets the content type wrong);
- `GET` and `HEAD` receive the Console; any other method on the Console path returns the JSON error of a nonexistent
  route;
- the page carries `Content-Security-Policy` (no inline script, `frame-ancestors 'none'` and
  `font-src 'self' data:`, because the IBM Plex fonts are embedded in the bundle CSS),
  `X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`.

## Runtime configuration

The Console is dressed by the `[ui]` block of `poph.toml`. The keys, defaults and validation rules are in
[`configuration.md`](configuration.md#console-customization-ui); this section says what the Console does with them.

- **Public route.** `GET /admin/v1/ui-config` needs no token and returns the resolved values: product name, logo,
  external login, help card, theme and links, plus the two authentication signals `auth_mode` and `pop_auth`. The
  response carries presentation values only, never a token, a key or
  organization data. The shape is in
  [`api.md`](api.md#console-runtime-configuration-get-adminv1ui-config).
- **Defaults.** Without `[ui]`, the Console behaves exactly as it does today: the product name `POP Harness`, no
  logo, the built-in login, no help text, no extra links and the SofaUI theme.
- **Restart.** The values are resolved when `poph serve` starts. After changing `poph.toml`, restart the process and
  reload the Console.
- **Logo.** `logo_url` is rendered under the Console CSP, `img-src 'self' data: https:`, so an `https` origin is the
  one that loads. The Console document keeps `Referrer-Policy: no-referrer`.
- **External links.** A link of `ui.links` opens in a new tab with `rel="noopener noreferrer"`.
- **Help and support.** Without `help.url`, the support card keeps today's behaviour and opens Diagnostics.
  `help.text` replaces the text of the card; with `help.url`, the card becomes an external link to that address,
  opened in a new tab with `rel="noopener noreferrer"`.
- **Theme.** The Console applies the colours of `ui.theme` over the SofaUI tokens; a token that is not set keeps the
  SofaUI value. The accepted tokens and colour forms are in
  [`configuration.md`](configuration.md#console-customization-ui).
- **Login handoff.** With no session and `login_url` set, the Console redirects to
  `<login_url>?<return_param>=<console-url>`, with the Console address URL-encoded as the value. The identity
  service authenticates the person and returns to `<console-url>#<token_param>=<jwt>`. The Console reads the
  fragment, validates the token through `GET /admin/v1/orgs?limit=200` (the same call as a typed token), keeps it in
  memory and `sessionStorage` and erases the fragment from the address. The token never goes to a server through the
  fragment, and no cookie shared across a parent domain is assumed. An invalid token shows the same error as a typed
  one, and the fragment is erased too. The handoff belongs to every installation that is not in the account
  mode: `[auth].pop_auth = true` turns it off, even when `login_url` still points at an old frontend.
- **Account mode.** `[auth].pop_auth = true` with `external` or `token+external` says that the issuer is the
  identity service that offers the account screens. Only then does the Console offer them — `/login` with e-mail and
  password, `/signup`, `/password/forgot` and `/password/reset` — against the identity HTTP API, and only then does it
  skip the handoff and hide the installation token form. A generic issuer keeps the legacy behaviour.
- **Account screen layout.** The four account screens share the structure of the previous product login, measured
  to within one pixel at 1920×1080, 1440×900, 1280×800, 1024×768, 768×1024 and 390×844. From 1080px up the screen is a
  1440px block centred in the window: a 640px brand column and an 800px form column holding a 480px card (login: card
  centred in a three-row grid, legal footer on the last row; sign-up: card at the top with the legal footer 28px
  above the bottom edge). Below 1080px the brand column gives way to a mobile bar with the logo, the card loses its
  fill and padding, and the legal footer follows the form; at 430px and below the login title shortens and "Create
  account" becomes a full-width button. Cards and inputs have no border, so the card padding is 1px larger than the
  previous bordered card's to keep the content boxes in place. The legal footer and the sign-up consent link to
  "Terms of use" and "Privacy policy" with `#` targets until the pages exist. The theme and language switch sits in
  the top corner of the brand column (of the mobile bar on narrow screens) and takes no part in the layout. The
  password hint's second sentence shows from 1080px up, and the e-mail hint on sign-up only there too.
- **POP Flow extension.** `[ui].pop_flow` turns on the optional POP Flow module without making it part of the
  Console build. With the flag off the Console performs no discovery request and renders neither the rail item nor
  the route. With it on, an account-mode session for the active organization fetches
  `/_pop-flow/manifest.json` with a bounded timeout, validates the ABI and the immutable same-origin entry,
  exchanges the human session at `/v1/auth/flow-access` and asks
  `/v1/pop-flow/orgs/{tenant}/capabilities` with the scoped credential and the POP Auth tenant from the exchange.
  The rail item and the `/orgs/:orgId/flows` route appear only for an enabled organization with a compatible
  manifest; the module bundle itself is imported only when the route is rendered. The Flow credential stays in
  memory, is renewed when it expires, is discarded on organization switch and logout, and reaches the module only
  through the host request callback, which refuses other origins, other tenants and methods outside `GET`, `POST`,
  `PUT` and `PATCH`.
  Manifest, MIME, ABI, capability and mount failures render a contained state inside the Console shell; the assistant
  panel is closed while an editor panel claims the contextual slot and restored when it releases it.
- **Product text.** `product_name`, `help.text` and the link labels are product text: they are rendered verbatim and
  stay out of the Console translation catalogue, so switching language does not translate them.

## Authentication and scope

- The same login screen accepts an **administrative token** (`pophg_…` global, `poph_…` org) or an
  **external identity token** (JWT issued by the issuer configured in `[auth.external]`). With
  `[auth].pop_auth = true`, `/login` becomes the account screen (e-mail and password against the identity service)
  and `/signup` creates the organization and its owner; without it there is no user registration in the Console:
  the external identity is issued by the identity service.
- The acceptance mode belongs to the server. `[auth].mode = "token"` (default) accepts only administrative
  tokens; `external` accepts only the issuer JWT (an administrative token answers `401`); `token+external`
  accepts both during migration. The configuration and the claims are in `docs/reference/api.md`, section Authentication.
- The token stays **in memory and in the tab's `sessionStorage`**; closing the tab ends the session. Nothing goes
  to a permanent `localStorage`, and the login screen says so.
- Token validation is a real call to the API (`GET /admin/v1/orgs?limit=200`). A typing error shows an inline
  message; an instance that is down shows a connection notice with the address.
- `401` in any call of an open session ends the session and goes back to the login with the notice "session ended".
- **Administrative token scope** comes from the prefix: `pophg_` is global and `poph_` is org.
- **External identity token scope** has no prefix and comes from the organizations the instance returns for that
  identity in the validation: more than one organization becomes global scope (the rail shows the selector); one
  becomes org scope, with the selector locked to it; none also falls to org scope, with an empty list. It is the
  `tokenScope` rule in `console/src/session/Session.tsx`.
- With any global scope, the rail has an organization selector; with org scope, the selector is locked to the
  organization itself — the UI does not offer what the server would refuse.
- An external token without an organization and without the platform scope (`poph:platform`) receives `403` in the
  validation and does not sign in. A platform token that sees a single organization signs in as org scope by the
  count; the server keeps authorizing the platform actions, but the screen locks the selector (known limit).
- `403` (valid token, wrong org) does **not** end the session: it shows the error of the call. Only `401` means
  an invalid token.

## Screens of this round (HR-38)

- `/login` — administrative token or external identity token, with a storage notice and a clear error.
- `/orgs` — organization list with a loading state (table skeleton), empty and error with "try again" ("try
  again").
- `/orgs/:org_id` — organization summary (slug, situation, version, retention, creation).
- Global shell: navigation rail with an organization selector, top bar with a trail, environment, instance health
  and sign-out; `?` opens the list of shortcuts.

Creating, editing and deleting an organisation already exists (HR-39a, below). Structure (categories and departments)
came in HR-39b, the **agent list with the Instructions tab** came in HR-40 and the **Knowledge base tab** in HR-41
(below). Products, files, routing, integrations, model and Jev and test chat arrive in the following tasks (HR-42 to
HR-49) and appear in the rail and in the agent tabs as "coming soon".

## Organisations: create, edit and delete (HR-39a)

The write operations use the same contract as the CLI and the API (`docs/reference/api.md`); the Console has no path of its own
to the database. What changes is only the way of operating:

- **Create** — `POST /admin/v1/orgs` with a name (required, up to 120), an optional slug (derived from the name when
  empty) and optional retention in days. The empty state of the list brings the CTA "Create first organisation". A repeated slug comes back as `409 conflict` and becomes an error on the `Slug`
  field, not a generic banner.
- **Edit** — `PATCH` with `If-Match: <version read>`. Without the header the API answers `428`; with an old version,
  `412 version_conflict`. On the `412` the screen **rereads** the organisation, starts using the current version and
  **keeps everything the operator typed**, with the notice "someone else saved before — review and save again". Nothing of the form is discarded.
- **Delete** — a high-friction dialogue: the operator types the slug to enable the button. The `DELETE` is tried
  without `force` first; if the API refuses because of content (`409 conflict`), the reason returned appears as it
  came, with the code, and the extra confirmation ("also delete agents, categories, departments and tokens") stays
  highlighted. Once the confirmation is ticked, the deletion repeats with `?force=true`.
- **States** — loading (skeleton), empty (with CTA), error with "try again" and error per field. The form does
  not close on an error: what was typed stays.
- **Accessibility** — every field has a label (`SofaField`), the focus goes back to the button that opened the
  modal/dialogue when it closes, and the `Tab`/`Enter`/`Esc` path was exercised in the component tests.
- **Scope** — an org token receives no create button, nor edit/delete of another organisation: the screen does not
  offer what the server would refuse (`403`).

### Component tests

New infrastructure in this delivery: **Vitest + Testing Library + jsdom**, in `console/`.

```bash
cd apps/pop-harness/console
pnpm run testar              # or `bash scripts/test.sh`, which is what the CI calls
```

They cover the create and edit forms (including the `412` path with the form preserved), the deletion confirmation
(refusal by link with the real reason and the `force` path) and the organisation list with loading, empty and error.
The test runs against a fake `fetch` — no network, no server.

`scripts/ci.sh` runs `console/scripts/test.sh`, which **declares itself skipped** when `console/node_modules` does not
exist, the same as the bundle build and the OpenAPI client check: the offline CI of a clean clone stays green.


## Departments and categories: screen and write (HR-39b)

Route `/orgs/:id/structure`, with the **Structure** item of the rail tied to the open organisation and a
shortcut in the organisation panel. They are two independent columns: **Departamentos** (create, edit, delete) and
**Categorias de produtos** (create, edit). Each column has its own loading, empty with CTA and error with "tentar de
novo"; a failure in one does not bring the other down.

- **Create and edit** use the same contract as the CLI (`poph department` and `poph category`, which write to the same
  database) and the `If-Match` of the version read. Name required (1 to 120), unique in the org case-insensitively. A
  repeated name comes back from the API and appears **on the Nome field**, with the real reason. Editing allows the
  situation (active, inactive, archived).
- **`412` when editing**: the screen rereads the record, starts using the current version and keeps what was typed,
  with the notice "someone else saved this department before you" ("someone else saved this department before
  you").
- **Delete department** — dialogue with the consequence written before the button: the screen lists the agents that
  use the department (as default or for transfer) and says that they stay without it. The button only enables with
  the exact name typed. The `DELETE` is sent **without** `force`: the API does not ask for confirmation for that and
  there is nothing to confirm beyond the name.
- **Category: create and edit** through the screen; the deletion has its own dialogue (section below).
- **An org token** sees and edits the structure of its own org (the server accepts it). The screen hides nothing of
  that: only the organisation itself (create/delete) is restricted to the global token.

### Category deletion (HR-39b, round 2)

Before, the API deleted the products of the category without a warning (measured: `DELETE` without a parameter
answered `204` and the products disappeared). The API started following the rule of the CLI and of the organisation:

- **Without `force`, with products or linked agents**: `409` with `code: conflict` and the message "the category has N product(s) and M agent(s) linked; … To confirm, repeat with force=true". The `details` brings `products` and
  `agents`. **Nothing is deleted.**
- **Without `force`, without a link**: `204`, as before.
- **With `force=true`**: deletes the category, its products (the foreign key is `ON DELETE CASCADE`) and removes the
  category from the agents. `204`.

On the screen, the dialogue "Delete category?":

1. On opening, it counts the products (of any situation, active, inactive or archived) and the agents that use the
   category, and writes the consequence with the names. Without a link, it says that only the record leaves and does
   not ask for `force`.
2. The button only enables with the exact name of the category typed.
3. The first attempt goes **without** `force`. If the API refuses, the real reason appears in the dialogue with the
   code (`conflict`) and the extra confirmation "Also delete the N products of this category" ("Also delete the N
   products of this category") is enabled.
4. With the confirmation ticked, the deletion repeats with `force=true`. The focus goes back to the "Delete" button
   of the row; `Esc` closes.

The count uses the product listing with `all=true` and pages only with `cursor`. **The product listing refuses `limit`
with `400`** (a server defect, see Limits): that is why the screen does not send `limit` on that route, and the page
has the default size of the server.

Server test: `deleting_linked_category_requires_force` (`crates/poph-server/tests/api.rs`). The mutation "delete
without checking `force`" fails the test. Component tests in `DialogDeleteCategory.test.tsx`, including the pagination
in two pages and the refusal of `limit`.

The agent count in the departments column comes from one read of the agent list; if it fails, the column shows
`agents: —` and the department list goes on normally.

## Agents and the Instructions tab (HR-40)

![POP Harness Console: the agents list and the Instructions tab of an agent](../images/console/console-instructions.png)

New routes: `/orgs/:org_id/agents` (list) and `/orgs/:org_id/agents/:agent_id/instructions` (tab 1 of the agent).
`/orgs/:org_id/agents/:agent_id` without a tab redirects to Instructions. The rail enables "Agentes" when there is an
open organisation and the trail starts showing `Organisations / <org> / Agents / Instructions`.

**Agent list** — `GET …/agents`. Selection and reading only: there is no create/edit/delete of an agent in this round,
and the empty state says where to create today (`poph agent create` or the API). Situation, default department (name
resolved by `GET …/departments`) and version appear in the table.

**Instructions tab** — structured form on the left and markdown preview on the right:

- **Reading:** `GET …/agents/{id}/instructions/current`. `404` means that the agent has no instructions yet: the
  screen opens with the defaults of the contract and already fills the assistant name with the agent name. Knowledge
  base and catalogue come enabled by default; the other tools do not.
- **Writing:** `POST …/instructions` when it does not exist (the expected version is `0`), `PATCH
  …/instructions/current` with `If-Match: <version read>` when it exists. The body sends **only `structured`**; the
  server composes the markdown and returns `markdown` + `version`, which the screen adopts.
- **Preview:** it is the `markdown` the server returns — the Console never reassembles the text. "Refresh preview" rereads the server; with a pending edit, the preview shows the last saved version and a notice
  explains that.
- **Version conflict:** `428` (without `If-Match`) and `412 version_conflict` are handled. On the `412` the screen
  rereads the instructions, starts using the current version and **keeps the draft** with the notice "someone else saved the instructions before you (now at version N)".
- **Unsaved changes:** changing screen through any internal link (rail, trail, agent list), changing the organisation
  in the rail selector, closing or reloading the page with a pending edit opens the notice with **Salvar e sair**
  ("save and leave"), **discard changes** and **Cancelar** ("cancel"). "Desfazer" ("undo") in
  the header returns the form to the last saved state.
- **Errors:** local validation (empty name, principle without a rule) comes back on the field itself without calling
  the API; `400 validation_error` from the API appears in the tools section when the reason is a tool outside V1, and
  in a banner in the other cases.
- **Keyboard:** `Tab`/`Shift+Tab` walk the fields, `Enter` on a button triggers it, `Esc` closes the dialogue (with the
  focus back to the trigger) and `Ctrl+S`/`Cmd+S` saves when there is a pending edit.

**Parity with the CLI** (same database, same config): what the screen writes, `poph instructions show --offline --org
<org> <agente>` reads; what `poph instructions update --offline --if-match <v> --file <json>` writes, the screen shows
on the next read. Measured in both directions in the test environment (`/tmp/hr40`, `poph serve` on a high port,
temporary database):

| direction | command | result |
|---|---|---|
| screen → CLI | `PATCH …/instructions/current` with `If-Match: 4` and the `{structured}` body the screen sends | `200`, version 5; `poph instructions show` prints "Beatriz Screen" and `extra_instructions` "Recorded by the SCREEN…" in version 5 |
| CLI → screen | `poph instructions update --if-match 5 --file cli3.json` | `GET …/instructions/current` returns version 6, "Beatriz CLI" and the recomposed markdown — it is what the tab shows |
| `428` | `PATCH` without `If-Match` | `{"code":"precondition_required"}` |
| `412` | `PATCH` with `If-Match: 1` (old version) | `{"code":"version_conflict","details":{"current_version":6,"expected_version":1}}`, and the record stays at version 6 |

The screen handles both conflicts without losing the draft; the component test `on 412 it rereads the instructions, adopts the new version and keeps what was typed` covers that path (the test case does not talk to the server: it uses a fake
`fetch`).

**Tests** — 7 component tests of the tab (`AgentInstructions.test.tsx`: loading, saving with `If-Match`, `412` without
losing the form, local validation, creation, API validation error and the unsaved-changes notice) and 3 of the list
(`Agents.test.tsx`: list with department, empty and error with "try again"). The `preparation.ts` of the tests
gained a no-op for `scrollIntoView`, which jsdom does not have and `SofaTabSwitcher` uses.

## Knowledge base of the agent (HR-41)

Route `/orgs/:org_id/agents/:agent_id/knowledge-base`, in tab 2 of the agent. The rail leads to the agent list; the
trail shows `Organisations / <org> / Agents / <agent name> / Knowledge base` (HR-49b).

Two columns:

- **Groups of the base** (`GET/POST …/knowledge`, `GET/PATCH/DELETE …/knowledge/{id}`): it lists the groups of the
  organisation, marks which ones **this agent** uses (the link comes in the detail of the group, `agents`) and allows
  linking/unlinking (`POST`/`DELETE …/agents/{agent_id}/knowledge/{group_id}`). Create and edit use the same contract
  as the CLI (`poph kb group`).
- **Excerpts** of the open group (`GET/POST …/knowledge/{group_id}/items` and `…/items/{item_id}`): title (up to 200),
  content (**up to 1000 characters**, live counter), tags and order. The limit is the server's
  (`LIMIT_CONTENT_ITEM`), not a choice of the screen.

**Concurrency:** the `PATCH` of a group and of an item sends the `If-Match` of the version read. Without the header the
API answers `428`; with an old version, `412 version_conflict`. On the `412` the screen rereads the record, starts
using the current version and **keeps what was typed**, with the notice "someone else saved …; review and save
again" — the same behaviour as the other tabs.

**Deletion:**

- **Group** — the API requires `force=true` **always** (without it, it answers `409`, even with the group empty) and
  deletes the items and the links with it. The dialogue counts the excerpts, lists the agents that use the group and
  only enables the button with the exact name typed; the confirmation is what replaces the `force` on the screen.
- **Excerpt** — confirmation by the exact title, with a simple `DELETE`.

**Index panel — what the API allows knowing.** There is no index state route in the administrative API (nor a count of
indexed excerpts, dimension or chunker version). The panel does not invent state:

| Situation | What the screen shows |
|---|---|
| Still without a write nor reindexing in this load | "Index not verified" ("index not verified"), with the path `poph kb status --offline` to consult the real state |
| After writing group/excerpt/link | "Index up to date" ("index up to date") if the server did not return `index_warning`; "Reindex needed" ("reindex needed") with the notice when it did |
| After "Reindex agent" ("Reindex agent") | "Index up to date" with the report (new, changed, unchanged, removed, embeddings, excerpts) |

**Reindexing is synchronous.** `POST …/agents/{id}/knowledge/reindex` only answers when the synchronisation ends; the
screen warns that it may take a while (the first one loads the embedding model) and does not close the tab. Without
the model installed the API answers `503 embedding_unavailable` and the screen says that the index did not change and
that the model needs to be installed — nothing is masked as success.

**Parity with the CLI** (same database, same config, test environment `/tmp/hr41`, `poph serve` at 127.0.0.1:18271):

| direction | command | result |
|---|---|---|
| screen → CLI (group) | `POST …/knowledge` with the body the form sends | `201`; `poph kb group list --offline` shows "Store policies", same description and version 1 |
| CLI → screen (group) | `poph kb group create --name "Questions frequentes"` | `GET …/knowledge` returns both groups, with the same ids |
| screen → CLI (excerpt) | `POST …/knowledge/{g}/items` | `201`; `poph kb item list --offline` shows the excerpt with tags and position |
| CLI → screen (excerpt) | `poph kb item create --group … --title "Forms of pagamento"` | `GET …/knowledge/{g2}/items` returns the excerpt created by the CLI |
| CLI → screen (edit) | `poph kb item update … --if-match 1 --title "… (edited by the CLI)"` | the `GET` of the item returns version 2 and the new position — it is what the screen displays |
| `428` | `PATCH` of group and of item without `If-Match` | `{"code":"precondition_required"}` on both |
| `412` | `PATCH` with the `If-Match` of an old version (7 on the group, 9 on the item) | `{"code":"version_conflict","details":{"current_version":1,"expected_version":…}}`, record intact |
| group deletion | `DELETE` without `force` → `409`; with `force=true` → `200` and the `GET` afterwards gives `404` | the screen always sends `force=true`, after the confirmation |

**Group deletion done in the browser, on the same test instance:** the dialogue counted the excerpt of the group, the
confirmation by name enabled the button, and the deletion took the group with the excerpt. Soon after, `GET
…/knowledge/{g}`, `…/{g}/items` and `…/{g}/items/{i}` answered `404 not_found` and `poph kb group list --offline`
listed only the group that was left — the same result as the command line. Nothing else in the base changed (the other
group and its excerpt stayed intact).

**Tests** — 15 component tests in `AgentKnowledge.test.tsx`: loading with the linked group open, group creation,
excerpt creation (body, counter and tags), local validation without calling the API, repeated name on the field, `412`
on the group and on the excerpt without losing the draft, group deletion with the count and `force=true`, unlinking,
reindexing with a report, the `503` of a missing model, the two empty states (group without excerpts and org without
groups) and the loading error with "try again". Console total: 49 tests.

The `testing/modal.ts` helper started waiting for the **state** (dialogue open and focus inside it) instead of a fixed
30 ms: under load, the initial focus of `FloatingFocusManager` lagged and the typing was lost in a field not focused
yet — the `DialogExclusion` test failed now and then without any defect in the product (measured: 1 failure in 8 runs
of the suite before; 0 in 6 runs with 12 CPU processes occupying the machine after). The server's `console.rs` gained a
counter in the temporary folder for the same reason: two tests that opened a database at the same instant shared the
folder and one brought the other down with "database is locked".

The wait ceiling of the asynchronous searches (`findBy*`/`waitFor`) went from 1 s to 5 s in `testing/setup.ts`: the
screens chain searches (agent → organisation → groups → group detail → excerpts) and, with the whole suite in parallel
and the machine busy, 1 s timed out sometimes — it was what the CI of another agent saw once in
`AgentKnowledge.test.tsx`. I could not reproduce it: 15 consecutive runs of the suite passed (3 idle, 5 with 12
cores busy, 6 with 24 processes), before and after the change. The bigger ceiling only costs time when something
really does not appear.

## Product catalogue (HR-42)

Route `/orgs/:org_id/products`, in the rail (item "Products", under "Management") and in the trail (`Organisations / <org> /
Products`). There is also a "Products" card in the organisation panel. The screen stays in the context of the
organisation, and not inside the agent (see Deviations).
**What the screen does**

- **Table** with every product (of any situation): product and identifier, other names, category, price as the
  customer sees it and unit, situation and the column **"Agents that offer it"**.
- **Filters** by name (including another name and the identifier, ignoring accents and case), situation (all, active,
  inactive, archived) and category. The filters run in the browser over the whole list already loaded.
- **Create and edit** through the same form (`ModalProduct`). Creating does not send the situation, because the API
  refuses `status` on creation. The price is typed in reais (`450` or `450,00`) and goes in cents. "Price as the customer sees it" ("price as the customer sees it") is optional and starts empty; the sending rule is in "Price as the
  customer sees it" just below.
- **Delete** through the confirmation dialogue (`DialogueDeleteProduct`), which only enables the button with the exact
  name typed. Before confirming, it says how many agents stop offering the product and that cart items that cite it
  lose the reference to it. The deletion is in two steps (HR-42g), described below.

**Deletion in two steps (HR-42g).** The screen does not know beforehand whether the product is in a cart (the
administration API has no cart read), so the first attempt goes **without `force`**:

1. Without a cart: the API deletes, the screen closes the dialogue, refreshes the list and shows the index notice when
   it comes. No extra confirmation appears.
2. With a cart: the API refuses with `409 conflict` and **deletes nothing**. The screen keeps the dialogue open, shows
   the reason as the API returned it and, in plain language, the count that came in the `409`: "This product is in N items of M carts. Deleting leaves those items as 'product removed from the catalogue', with the price already recorded." Only then does the extra confirmation appear **"Delete anyway: N cart items stay as 'product removed from the catalogue'"** ("Delete anyway: N cart items stay as 'product removed from the catalogue'").
   Ticked and with the name typed, the button "Delete product" sends `?force=true` and concludes.

The design follows the one of the category (HR-39b): the extra confirmation stays in the dialogue itself, with the name
still typed, and there is no second button. Deviation recorded in the Deviations below. An error that is not `409` (for
example `404`) appears as it came and the dialogue does not close; `Esc` closes without deleting.

**Price as the customer sees it (HR-42d).** The API always returns the calculated text (`R$ 8.900,00`), and does not
say whether someone typed a text of their own. That is why the screen does not fill the field with the returned value:

- the field **starts empty**; below it, the line "As the customer sees it: …" shows the text in force today (the stored one,
  if there is one, or the one calculated from the value typed in cents, with no extra call to the server);
- `price_text` **only goes in the body** when (a) the operator typed in the field (the typed text goes; empty goes back
  to calculating), or (b) the price in cents changed and the field was not touched: it goes empty, so that the customer
  does not keep seeing the old value;
- in the other cases the field does not go in the body and the server keeps the stored text;
- the button "Go back to calculating the text from the value" appears when
  there is a text of its own and sends empty.

Deviation from the request: rule (b) was not in the request, which foresaw sending nothing when only the price changes.
Without it, a product with a stored text of its own (for example, "R$ 320.00 per visit") would keep showing the old
value to the customer after the price change. The cost is that the price change deletes the text of its own; the screen
warns about that on the field before saving.

**Routes used** (contract of `docs/reference/api.md`, without change):

| Action | Route |
|---|---|
| List (all situations) | `GET /admin/v1/orgs/{org}/products?all=true`, paging only with `cursor` |
| Create | `POST /admin/v1/orgs/{org}/products` |
| Read (after a `412`) | `GET /admin/v1/orgs/{org}/products/{id}` |
| Change | `PATCH /admin/v1/orgs/{org}/products/{id}` with `If-Match` |
| Delete | `DELETE /admin/v1/orgs/{org}/products/{id}` (without `force`, see Limits) |
| Categories (filter and form) | `GET /admin/v1/orgs/{org}/categories` |
| Agents (column and dialogue) | `GET …/agents` and `GET …/agents/{id}` (categories of each one) |

**Concurrency:** the `PATCH` sends `If-Match` with the version read. Without the header the API answers `428`; with an
old version, `412 version_conflict`. On the `412` the screen rereads the product, starts using the current version and
**keeps everything that was typed**, with the notice "Someone else saved this product before you (now at version N)…". Saving again writes with the new version.

**Search index:** creation, change and deletion return `index_warning` when the product index did not update (for
example, without the embedding model installed). In that case the screen shows a notice at the top with the text of
the API; the write is saved, only the agent search is left for after the reindexing.

**Column "Agents that offer it":** it follows the rule of the server (`visible_do_agent`). An agent without any
linked category sees the whole catalogue; with categories, it only sees products of them. That is why an agent without
a link enters the count of every product. If the agent read fails, the column shows "—" and the catalogue goes on
normally.

**Permission:** an org token sees and changes only its own organisation. Measured: `GET` of products of its own org
`200`, `POST` in its own org `201`, and products or a product of another org `403`.

**Proof of parity with the CLI (HR-42), in both directions, with the server up and a temporary database:**

```bash
# screen → CLI: the screen created "Parity by the screen" (category Orthodontics, R$ 180,00)
poph product list --offline --org clinica-hr42 --all     # shows the product at R$ 180,00
poph product show --offline --org clinica-hr42 screen-parity   # version 1, situation active
# CLI → screen: the CLI changed the same product
poph product update --offline --org clinica-hr42 --if-match 1 \
    --name "Parity by the CLI" --price 25000 --status inactive screen-parity
# The screen, read again, shows "Parity by the CLI", "R$ 250,00", "Inactive", version 2.
```

Screen script in Chrome, against the test server: 22 of 22 business steps ok (login, filters, create, index notice,
`412` with the name preserved and the following save in version 3, situation Inactive, `Esc` returning the focus to the
Editar button, deletion with the exact name and `404` afterwards, labels of every field and empty-name validation). The
console check reported only the deliberately triggered `412`s and a `404` of `favicon.ico`, which the server does not
serve (also seen in HR-39b).

**Component tests:** `ModalProduct.test.tsx` (creation body with cents and lists, without `status` and without an empty
`slug`, validation without calling the API, API field error on the field, `412` preserving the form and saving with the
new version), `DialogDeleteProduct.test.tsx` (button only with the exact name, agent count, `DELETE` without `force`
without a cart, real reason of the refusal, `409` with the count without deleting and the extra confirmation that sends
`force=true`, `Esc` on the second step) and `Products.test.tsx` (listing without `limit`, agent count, filters, empty,
no-result and error states).

## Agent files and Routing (HR-43)

The two tabs stay inside the agent, with the routes `/orgs/:org_id/agents/:agent_id/files` and
`/orgs/:org_id/agents/:agent_id/routing`, in the same tab bar as Instructions and Knowledge base. Trail:
`Organisations / <org> / Agents / Files` (or Routing).

**Files (library the agent may send to the customer)**

- Table with name and description, type, size, the beginning of the SHA-256 and the remove action.
- **Upload file**: modal with the file field, name shown to the customer (up to 200 characters) and description for the
  agent (up to 500). Accepted types: PDF, Word (`.docx`), Excel (`.xlsx`/`.xls`), PowerPoint (`.pptx`) and image
  (JPEG, PNG, WebP, GIF).
- **Limit of 16 MB per file**: whoever passes the limit is refused **when choosing the file**, with the size at which
  it passed. The API is not called. If the server refuses (wrong type, empty file, body above the limit), the reason it
  returns appears on the file field, as it came.
- **Remove**: confirmation by typing the file name. The deletion has no undo; to bring it back, the file has to be sent
  again.
- Without `If-Match`: the library has no version (docs/concepts/files.md).

**Routing (where the conversation goes and when it goes to a human)**

- **Default department**: where the conversation starts. It lists the departments of the organisation (Structure);
  an inactive department appears with "(inactive)" ("inactive").
- **Transfer to a human attendant** (on/off) and **destination human department** (required with the transfer on,
  validated before the call).
- **Transfer reasons**: up to 15, with up to 300 characters each. Empty reasons are not written. They stay in
  `jev_json.handoff_situations` of the agent, which is what the engine reads today (see Deviations).
- **Write with `If-Match`** of the agent version. The screen sends only what changed; when the reasons change, it sends
  the whole `jev_json`, with the other keys of the agent (farewell, gates) as they were read.
- **412**: the screen rereads the agent, starts using the current version and **keeps what was typed**. Because the send
  is only of what the operator changed, a change made by someone else in another field is not undone. Same message as
  the other tabs.
- **428 and other errors**: shown with the real code and reason of the API.
- Buttons "Discard changes" and "Save routing" ("Save routing"); `Ctrl+S` saves. Leaving with a pending change
  goes through the unsaved-changes guard.

**Routes used (`docs/reference/api.md`, without a contract change)**

| Operation | Route |
|---|---|
| list files | `GET /admin/v1/orgs/{org}/agents/{agent}/files?limit=200` |
| upload file | `POST /admin/v1/orgs/{org}/agents/{agent}/files?filename=…&name=…&description=…` (binary body, `application/octet-stream`) |
| remove file | `DELETE /admin/v1/orgs/{org}/agents/{agent}/files/{file}` |
| read agent (routing) | `GET /admin/v1/orgs/{org}/agents/{agent}` |
| write routing | `PATCH /admin/v1/orgs/{org}/agents/{agent}` with `If-Match` |
| departments | `GET /admin/v1/orgs/{org}/departments?limit=200` |

**Parity with the CLI (measured in both directions, same base `/tmp/hr43`)**

- Files: the upload with the body of the screen appears in `poph file list --agent beatriz --offline`; the
  `poph file upload` appears in the API that the screen reads; the removal done through the API disappears from the CLI,
  and the one removed through the CLI (`poph file delete`) disappears from the API. The CLI refuses above 16 MB and
  writes nothing.
- Routing: the `PATCH` with the body of the screen appears in `poph agent show --json` (default department, transfer,
  human department and `jev.handoff_situations`, with the farewell preserved); `poph agent update --if-match <v>
  --department … --handoff false --jev-json '…'` appears in the API that the screen reads. With an old version, the CLI
  refuses with the same conflict (expected 1, current 8).

**End to end in Chrome, against the test server (port 18291):** upload through the screen (appears in the list), 16 MB
+ 1 byte refused on the screen before the send, removal with the name typed (checked in the API), department and
transfer written by the screen, a `412` caused by a change made through the API before the save (version notice,
department and reason typed kept) and the following save in the current version. The farewell configured in the agent
stays in the `jev_json` after writing the reasons.

**Component tests:** `AgentFiles.test.tsx` (list and `limit=200`, empty state, upload with name and description in
the query and the `File` itself in the body, refusal of 16 MB before the API with the size, server reason on the file
field, removal with the exact name). `AgentRouting.test.tsx` (loading of the routing, `PATCH` only with what
changed and `If-Match`, `jev_json` with the other keys, `412` with reread and draft preserved, human department
required without calling the API, 300 characters and 15 reasons, real code and reason of the API, button disabled
without a change, empty state of departments). The 67 previous tests remain green.

## Decisions of this delivery (HR-43)

- **Transfer reasons in `jev_json.handoff_situations`**, not in `scope.handoff.reasons` of the instructions (see
  Deviations).
- Limit of 15 reasons and 300 characters applied **on the screen**; the API accepts more (measured: 16 reasons and one
  of 301 characters were written).
- Default department and human department **do not go back to "none"** after being defined: the API treats `null` as
  "do not touch" (measured: "nothing to change") and accepts `""` only as an error.

## Deviations of this delivery

| Spec | What was done | Why |
|---|---|---|
| Transfer reasons in `scope.handoff.reasons` of the instructions (UX_SPEC §3.x, Routing tab) | Written in `jev_json.handoff_situations` of the agent | The engine reads `handoff_situations` (`poph_jev::handoff_situations_from_agent`, called in the turn of `poph-agent`). `scope.handoff.reasons` exists in the contract, but the engine does not read it; writing there would change nothing in the service. |
| Files tab with text extraction and a full SHA-256 column (UX_SPEC) | Type, size and the beginning of the SHA-256 | The API does not return text extraction; the full SHA-256 stays in the detail. |
| Delete file with a generic confirmation | Confirmation by the file name, like the rest of the Console | Same lock as the other deletions; the library has no `force`. |

## Known limits (HR-43)

- **Lists without pagination** (medium, above 200 records): files and departments read only 200.
- **Reasons without a limit in the API** (medium): the API writes any quantity and any size in `jev_json`; the limit of
  15 × 300 only exists on the screen. Whoever writes through the CLI or the direct API (`poph agent update --jev-json`)
  may pass the limit that the Jev documents.
- **It is not possible to go back to "no" department** (medium): once defined, default department and human department
  only swap value. The screen does not offer the empty option.
- **File deletion without undo** (medium, by design): the record leaves; the content stays on the disk until retention
  deletes what has no owner.
- **Size displayed by the CLI** (low, outside the Console): `poph file upload` refuses 16 MB + 1 byte with
  "16.000000953674316 MB"; the message is right, the precision is not.
- **A department that leaves changes the agent without changing the version** (low, inherited): deleting a department
  undoes the agent link without raising its version, so an agent form opened before does not receive `412`.
- **Bundle size** (low): the Vite build passed 500 kB (a warning, not an error).
- **No automated browser test in the CI** (low, already recorded): the screen proof was manual (Chrome, script above),
  and the CI runs the component tests.

## Agent integrations (HR-44, HR-44d and HR-44e)

The tab stays inside the agent, on the route `/orgs/:org_id/agents/:agent_id/integrations`, in the same tab bar as the
others. Trail: `Organisations / <org> / Agents / Integrations`.

**What the screen does**

- **Lists** the agent's integrations with type (`kind`), situation, connection state, whether there is a stored
  secret, how many configuration fields are stored, version and the edit and delete actions.
- **Creates** with type (required, up to 60 characters on the screen), situation and, when the type declares a plugin
  in the server, the **form generated from the manifest** (section below). Without a manifest for the type, the body is
  only `{ "kind": …, "status": … }` and no configuration is written.
- **Edits** the situation (`active`/`inactive`/`archived`), the configuration and the secrets with `If-Match` of the
  version read. The type is read-only after creation (the API refuses a `kind` swap).
- **Deletes** with confirmation by typing the type. The API does not ask for `force` here, and the screen does not send
  it.
- **Secrets**: the response brings only `has_secret` and the **names** of the filled fields (`secrets_filled`).
  The value never leaves the server; the screen shows "stored (not shown)" ("stored, not shown") or "no secret"
  ("no secret") and has no field to read it.

### Plugin form (HR-44e)

**The form comes from the plugin, not from the Console.** When choosing (or opening) a type, the screen reads
`GET /admin/v1/orgs/{org}/manifests/{kind}` (HR-44c) and draws `FormSchema` with the `configuration` and the
`secrets` that the manifest declares — no integration has a hand-written form. The same component already drew the
real schema of `poph-plugin-eco`; now it receives the real source from the server.

- **Type enumeration:** while the operator types, the read waits 400 ms (it does not bring the plugin up on every key);
  when editing it is immediate. While it reads, the save button warns and does not send.
- **`200`:** it draws the fields (text, number, boolean, `enum`, required, `default`, `title` and `description`) and
  sends `config_json` in the `POST`/`PATCH` with the types of the schema (number as number, boolean as boolean; an empty
  field stays out of the object).
- **`404`:** this type declares no plugin in the server. The screen warns ("This type has no form" — "this type
  has no form") and creates with type and situation only — it **never** writes configuration without a schema (the API
  would answer `422`).
- **`503 manifest_unavailable`:** the plugin is declared and did not answer the handshake. The screen explains, shows
  the code and **does not allow saving**, because the server would refuse the creation in the same way. A transport
  failure and a manifest without an object schema fall into the same block.
- **Secret:** field `password`, starts **always empty**, only goes in the body when the operator types. Left blank it
  keeps what is stored; typing swaps it; the field warns "already stored: leave blank to keep it, type to change it". A non-required secret may be removed
  through a box ("Remove this secret on saving"), which sends `""`. `secrets_filled: null` (cipher key swapped) becomes "stored, but the current key cannot read it" — never "empty".
- **Configuration already stored:** the form starts from the `configuration` returned by the integration, overlaid on the
  `default`s of the schema. On saving, keys the form does not draw (nested object, `additionalProperties`) are
  preserved; the ones drawn blank leave.
- **Field error:** `400 validation_error` with `details.field` (`config_json.sender`, `secrets.token`, nested with a
  dot) falls on the right field, with the reason of the API; the rest goes to the general notice, with the real
  `code`/`message`.
- **`412`:** rereads the integration, adopts the current version and **keeps the configuration and the secrets typed in
  this session**, with the same message as the other tabs. The following save uses the new version.

### WhatsApp: pairing, state and disconnection (HR-44d)

In the integration of `kind = whatsapp`, the panel of the screen uses the three admin routes of HR-44b. Before this
round the tab declared that the API did not have them; now it operates for real.

- **Connect / generate QR** (`POST …/whatsapp/qrcode`, `If-Match` of the version read): it draws the QR from
  `qrcode.base64` (data URL) and shows the round (`qrcode.count`) and the `pairing_code` when it comes. Device already
  connected (`state: open`, `qrcode: null`) → notice "Device connected" ("device connected"), without a QR.
- **Optional number**: field "WhatsApp number (optional)", only digits with a country code (10 to 15). Blank, the
  pairing is by QR (no body in the call); with the number, the body is `{"number": …}` and WhatsApp also returns the
  8-character code. A number outside the format is refused on the screen, without calling the API.
- **Check state** (`GET …/whatsapp/state`): shows the live `connection_state` and updates the row of the list. In
  `awaiting_scan`, the screen queries on its own **every 4 s, at most 45 times (~3 min)**, stopping on connecting, on
  an error, on the button "Stop automatic query" and on leaving the screen.
- **Disconnect device** (`POST …/whatsapp/disconnect`, `If-Match`): opens a confirmation saying that the device stops
  receiving and sending and that **the integration stays registered**. The button is disabled when the state is already
  `disconnected`.
- **No countdown**: `expires_at` is always `null` (Evolution v2 does not report validity). The screen says that the QR
  changes on its own every ~20 s and offers "Generate another QR" when the QR is on the screen.
- **Secret and QR do not leak**: the screen never reads nor displays a secret, and the `base64` of the QR does not go to
  the browser console (checked in the automated capture).

**Routes used**

| Operation | Route |
|---|---|
| list | `GET /admin/v1/orgs/{org}/agents/{agent}/integrations?limit=200` |
| create | `POST /admin/v1/orgs/{org}/agents/{agent}/integrations` (body `{kind, status}`) |
| reread (after `412`) | `GET /admin/v1/orgs/{org}/agents/{agent}/integrations/{id}` |
| change situation | `PATCH /admin/v1/orgs/{org}/agents/{agent}/integrations/{id}` with `If-Match` |
| plugin manifest | `GET /admin/v1/orgs/{org}/manifests/{kind}` |
| delete | `DELETE /admin/v1/orgs/{org}/agents/{agent}/integrations/{id}` |
| generate QR | `POST …/integrations/{id}/whatsapp/qrcode` with `If-Match` (optional body `{number}`) |
| live state | `GET …/integrations/{id}/whatsapp/state` |
| disconnect | `POST …/integrations/{id}/whatsapp/disconnect` with `If-Match` |

**Version conflict:** the configuration writes (`PATCH`) and the two WhatsApp ones require `If-Match`; without it `428
precondition_required`, old version `412 version_conflict` with `details.current_version`. On the `412` the screen
rereads the integration, starts using the current version and keeps what the operator chose (situation or panel), with
the same message as the other tabs. The two WhatsApp routes **do not raise the version**: `connection_state` is an
execution state, not an edit.

**Panel errors** appear with the real message, operation hint and code, among them: `409 whatsapp_not_configured`
(integration without an Evolution instance declared in the server configuration), `503 evolution_unavailable`
(without a key or service down), `409 integration_not_whatsapp`, `502 evolution_refused` and `502 evolution_without_qr`.

**What the API still does NOT offer:** nothing that this tab consumes. The configuration through a form generated from
the manifest left the drawing board in HR-44c (manifest route and `config_json`/`secrets` accepted) and has been on the
screen since HR-44e. A type without a declared plugin remains without a form — it is the case of `whatsapp`, which
operates through Evolution and is created with type and situation only.

**HTTP proofs of the plugin form (HR-44e)** — real server at `127.0.0.1:18361`, database `/tmp/hr44e/e2e`,
`[plugins].integrations` pointing at the real `plugin-eco`, token in a 0600 file (never printed), bodies equal to the
ones the screen sends:

```
GET  …/manifests/eco                            → 200 {name:"Eco (exemplo)", version:"0.1.0",
                                                    configuration:{required:["sender"],enum:"inverter"},
                                                    secrets:{required:["token"]}}
GET  …/manifests/whatsapp                       → 404 not_found (kind with no plugin declared)
POST integration without sender                 → 400 {field:"config_json.sender",reason:"required"}
POST integration with field "cor"               → 400 {field:"config_json.cor",reason:"is not in the schema"}
POST valid integration                         → 201 v1 {has_secret:true, secrets_filled:["token"],
                                                    configuration:{mode,sender}}
GET  of the integration                         → 200 with configuration and secret names; 0 occurrences of the value
PATCH without If-Match                          → 428 precondition_required
PATCH If-Match: 9                               → 412 {current_version:1, expected_version:9}
PATCH If-Match: 1 (new config and secret)       → 200 v2
PATCH removing a required secret                → 400 {field:"secrets.token",reason:"required"}
POST whatsapp with config_json                  → 422 manifest_unavailable (still without a form)
GET  /orgs/{org}/agents/{agent}/integrations   → 200 text/html (SPA)
secret in the server log / in the database     → 0 and 0; column secrets_enc with 58 bytes of ciphertext
```

**On the screen (real browser, server above):** login with the token, Integrations tab, "New integration", type
`eco` → the form appears with "Plugin configuration “Eco (example)” (version 0.1.0)", the `inverter` mode, "Sender name *" (required) and "Channel token *" as an **empty** password field (capture shown in the delivery chat; the
browser script is manual, outside the CI).

**Parity with the CLI: does not apply.** `docs/reference/api.md` records integrations as an **exception**: the CLI has no
integration command. The proof is by HTTP, with the same body the screen sends.

**HTTP proofs (test server at 127.0.0.1:18331, database `/tmp/hr44d`, fake Evolution at 18198)**

```
POST …/whatsapp/qrcode without If-Match              → 428 precondition_required
POST …/whatsapp/qrcode If-Match: 1               → 200 {state:"connecting", connection_state:"awaiting_scan",
                                                       qrcode:{base64:"data:image/png;base64,…",code,count:1},
                                                       expires_at:null}
GET  …/whatsapp/state                            → 200 {state:"close", connection_state:"disconnected"}
(celular escaneou: controle da Evolution falsa)  → aberto
GET  …/whatsapp/state                            → 200 {state:"open", connection_state:"connected"}
POST …/whatsapp/disconnect If-Match: 0           → 412 version_conflict {current_version:1, expected_version:0}
POST …/whatsapp/disconnect If-Match: 1           → 200 {connection_state:"disconnected", disconnected:true}
GET  …/whatsapp/state                            → 200 {state:"close", connection_state:"disconnected"}
POST …/whatsapp/qrcode (integration not declared) → 409 whatsapp_not_configured
GET  …/whatsapp/state (integration that does not exist) → 404 not_found
grep of the Evolution key and of the number in the server log → 0 occurrences
```

**End to end in Chrome (Playwright, Console served from the `console/dist` folder at 18341, API at 18331, fake
Evolution at 18198; token read from a file, never printed)**

- Opens on the deep link with the panel; no QR countdown.
- Pairing by number: QR drawn from `base64` (`naturalWidth` 210), code `ABCD-1234` and round.
- The phone "scans" (control of the fake one) → "Check status" shows "Device connected" and the QR leaves the
  screen.
- "Disconnect device" opens the confirmation; confirming shows the notice, the list goes to "Desconectado" and the
  integration stays registered. The fake Evolution recorded the logout.
- Live 409: the integration without a declared instance shows the reason and the hint, without breaking the tab.
- No message in the browser console contains the `base64` of the QR.

Captures: `/tmp/hr44d/shots/{qr,connected,disconnect,disconnected,409}.png`.

**Component tests (8 new; 101 before, 109 after)**

`screens/AgentIntegrations.test.tsx` started covering, besides the 6 of HR-44: QR drawn from `base64` with `If-Match`
and without a body; pairing by number with refusal of an invalid format; "apparatus connected" without a QR; `409
whatsapp_nao_configurado` and `503 evolution_indisponivel` explained without breaking the tab; "Check status"
updating the screen; disconnection with confirmation, `If-Match` and focus returned to the trigger; `412` of the
disconnect rereading the version and keeping the panel usable.

**Component tests of HR-44e (8 new).** Still in `AgentIntegrations.test.tsx`: the manifest form drawn with a required
field and a masked secret; a type without a manifest warning and creating with type and situation only; `config_json`
with the types of the schema and a blank secret **outside** the body; a typed secret sent and a required one charged
before the API; `400` from the API on the field it points at; `412` rereading the version and keeping the configuration
and the secret typed; a plugin that did not answer the handshake explained without allowing the save. The Console suite
closed at **147 green tests** (including the 28 of the Model and Jev tab, HR-45, which entered in parallel).

## Decisions of this delivery (HR-44, HR-44d and HR-44e)

- **The form belongs to the plugin, not to the Console.** Any plugin that speaks the protocol gains a screen without a
  line of code per integration; a type without a manifest remains without a form.
- **`503` blocks the save; `404` does not.** A declared plugin that did not answer is an operation failure (writing
  would give `422`); a type without a plugin is a normal case (create with type and situation only).
- **Manifest read with a 400 ms wait while typing the type.** Without that the server would bring the plugin up on
  every key; when editing (type already defined) the read is immediate.
- **Configuration starts from what is stored.** Keys the form does not draw (nested object, `additionalProperties`) are
  preserved on saving; only the drawn ones can be deleted, and a blank field leaves the object.

- **The connection state is not editable by hand.** Whoever writes it is the channel (webhook) and the WhatsApp routes;
  allowing `connection_state` to be edited would make the screen record a connection that does not exist.
- **No countdown.** Evolution does not report the validity of the QR; a countdown would be an invention. In its place:
  "Generate another QR" and the notice that the code rotates on its own.
- **Short loop only during `awaiting_scan`** (4 s, up to 45 queries), with an explicit stop. Outside that, the state is
  read when the operator asks ("Check status") or when the tab loads.
- **Disconnecting asks for a simple confirmation, not the typing of the name**: stopping the pairing is reversible
  (generate another QR) and deletes no data; the high friction stays for deletion.
- **Deletion confirmation by the type** (not by the id): the standard dialogue asks for a short, readable text; when
  there are two integrations of the same type, the dialogue shows the id to differentiate them.
- **Form by schema delivered as a tested piece**, outside the screen, because the source of the schema (manifest
  route) was missing — see above.
- **The WhatsApp number is optional and validated on the screen**; the server passes the number to Evolution without
  validating the format, so the lock is the screen's.

## Deviations from the UX_SPEC (HR-44 and HR-44d)

| Spec | What was done | Why |
|---|---|---|
| Status panel with the number in E.164, webhook latency and "See logs" | Connection state, instance, integration id and the optional number field for pairing | The API does not keep the number of the connected device, webhook latency nor exposes logs; inventing the fields would be worse than saying what is missing. |
| Buttons "Pausar Service" and "Disconnect Instance" | "Pausar" ("pause") is the situation (`active`/`inactive`/`archived`); "Disconnect device" is the new route | Both actions now exist, with names that say the effect. |
| QR modal with a 30 s counter and a digit code | QR with the round, pairing code (when there is a number) and the button "Generate another QR", without a counter | Evolution does not report validity; a 30 s counter would be an invented number. |
| Dynamic manifest form on the screen | Form generated from the plugin manifest, delivered in HR-44e | The form is the plugin's (JSON Schema), without code per integration; a type without a declared plugin remains without a form, and the screen says that instead of inventing fields. |

## Known limits (HR-44 and HR-44d)

- **QR without reported validity** (medium, when pairing): the screen does not know when the code expires; whoever takes
  too long has to click "Generate another QR". The `count` is the only sign of a swap.
- **The instance has to be declared in the configuration** (medium, when operating): there is no way to create the
  integration ↔ instance association through the API/Console; without it, the panel explains the `409` and does not
  pair.
- **State loop only with the tab open** (low): once the tab is closed, the state stops being queried; the server writes
  the state that the webhook or the last query brought.
- **`GET …/whatsapp/state` writes to the database** (low): the read updates `connection_state` without raising the
  version nor auditing — it is the design of the route, not of the screen.
- **One instance per integration** (low, unusual configuration): if the same integration appears in two instances, the
  first one answers.
- **A state outside the vocabulary appears as it came** (low): Evolution returning something different from
  `open`/`connecting`/`close` becomes `unknown` in the server and the screen does not break.
- **The form by schema is generated from the manifest** (medium, when debuting a plugin): the first read of each type
  brings the plugin up through the handshake (and the failure stays 30 s in the cache); swapping the plugin binary
  requires restarting the server. A type not declared in `[plugins].integrations` has no form and can only be created
  with type and situation.
- **Validation is a subset of JSON Schema** (medium, when registering): `pattern`, `oneOf`, `allOf` and `format` are not
  checked (neither on the screen nor in the server); a field outside the schema is refused, except
  `additionalProperties: true`. Nested object and list are not drawn by the form — they are preserved as they came, but
  can only be edited through the API.
- **`PATCH` of configuration replaces the whole object** (medium, when operating through the API): the screen sends the
  complete object (stored + editable fields); a partial change from outside has to send everything.
- **The secret is not verifiable by the screen** (low, when operating): the API stores it, but does not test the
  credential; knowing whether it is valid is up to the plugin in the handshake. Removing a required secret is refused by
  the server.
- **Swapped cipher key** (high, when rotating `POPH_CIPHER_KEY`): the old secrets become unreadable; the screen shows
  "stored, but the current key cannot read it" and they have to be typed again. Without `POPH_CIPHER_KEY`, writing
  a secret answers `503 cipher_unavailable` and nothing is written in the clear.
- **One panel per integration of type `whatsapp`** (low): with many integrations of the same type the page becomes
  long; the list of HR-43 also does not paginate above 200.
- **List without pagination above 200** (medium): it asks for `limit=200` and ignores the cursor, like the others.
- **Deletion without undo** (medium, by design): the lock is typing the type; what is deleted does not come back.
- **Type not normalised** (low): `whatsapp`, `WhatsApp` and `whatsapp ` are different types for the server; the screen
  removes leading and trailing spaces, but does not change the case.
- **Connection state may become old** (low): the screen updates on loading and when the operator asks; outside the
  `awaiting_scan` loop, there is no automatic query.
- **Bundle size** (low): 535 kB in the build (Vite warning, not an error).
- **No browser capture in the CI** (low): the screen proof is the automated script above (local Playwright, outside the
  CI); the CI runs the component tests.


## Model and Jev of the agent (HR-45)

**What the screen does.** The "Model and Jev" tab (`/orgs/:org/agents/:agent/model-jev`) stopped being "coming soon". It
reads and writes, in the same agent as the other tabs:

- **Model:** provider, model, temperature (0 to 2), maximum output tokens and maximum context tokens. Empty temperature
  and maximum output show "inherits the server default" while the agent has no value.
- **Service and tools:** tool rounds per turn and tools per message.
- **Base search (RAG):** top-k (1 to 50) and minimum relevance cut (0 to 1).
- **Jev:** the switch "Turn the Jev off in this agent" ("turn the Jev off in this agent", `active: false`) and the eight
  gates (G1 to G8). Each gate has three states: **inherit** (no key in the agent, the factory default applies), **on**
  and **off**. Each row says in one sentence what the gate decides and how it is today in the agent.
- **Preserved keys:** `handoff_situations`, `farewell`, `response_safe`, `g7_action` and `g7_response` appear as
  "definida" ("defined") or "not defined" and come back intact on saving. Any unknown key also comes
  back intact.

**Routes.** No new route. Reading: `GET …/agents/{agent_id}`. Writing: `PATCH …/agents/{agent_id}` with `If-Match` of
the agent version. The contract (`docs/reference/api.md`, OpenAPI, `schema.d.ts`) did not change.

**How it writes.**

- Only what the operator changed relative to what they saw goes in the body. An untouched field is not sent.
- `jev_json` is replaced whole by the API. That is why the screen starts from the **current** `jev_json` (reread after
  a `412`) and touches only the gates and the switch. A gate that changes is written inside `gates` (format of
  `docs/concepts/jev.md`), and its copy at the root of `jev_json` leaves, so that it does not apply again behind the screen's
  back.
- A gate going back to "inherit" removes its key. If `gates` becomes empty, the key leaves. The other keys stay.
- Range validation happens on the screen, before calling the API. A field error the API returns appears on the field;
  the others appear with the real code and message.

**`412` (outdated version).** The screen rereads the agent, starts using the current version and the current
`jev_json`, and **keeps what was typed**. It also keeps the base the operator saw, so the next save sends only the
difference. It does not undo the change of whoever saved before in other fields.

**Effect on the turn.** The change applies on the **next turn**, without a restart. The turn checks the agent version
before each message (`load_verify`); when the version changed, it rereads the agent and uses the new values.
Proven: test `change_of_version_invalid_o_cache` (`poph-agent`) and the version changing on every write in the
end-to-end proof. **Not proven:** a real turn with the text model.

**Factory default.** The text "inherits the factory default" uses the default of the code: G3, G5 and G8 on; G1, G4,
G6 and G7 off (`GatesJev::default()`). The server configuration (`poph.toml`) may have changed that, and the screen
cannot read that configuration.

**Parity with the CLI (proven in both directions).**

- Screen → CLI: after writing model `gemini-412-test`, temperature 0.4, top-k 5 and the gates G4 and G8, the CLI
  `poph agent show <agent> --json` showed the same values, version 8, and the `jev_json` with the preserved keys.
- CLI → screen: `poph agent update <agent> --if-match 8 --rag-top-k 4 --max-tool-calls 6 --jev-json '…'` (version 9).
  The API and the reloaded screen showed top-k 4, tools 6, temperature 0.4, G6 on and the switch off. With an old
  version, the CLI refused with a conflict (expected 7, current 9).

**Deviations from the UX_SPEC (tab 7).**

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

**Known limits (HR-45).**

- **Medium, API (wrong error message):** when a value leaves the database range (window 9000 ms, top-k 51, cut 1.5,
  context below 1000), the API answers 400 with "field `slug` invalid: a record with that value already exists in this
  org". The cause is `poph-store` (`from_write`): any constraint violation becomes "repeated unique index" on the fixed
  `slug` field. The value is refused (correctly), only the message deceives. The screen does not get to send those
  values, but whoever uses the API or the CLI sees the wrong message. Fix: map only `UNIQUE` to conflict and treat
  `CHECK` as validation of the right field. Outside the terrain of the Console.
- **Low, API:** temperature has no constraint in the database: the API accepted 3.0 (confirmed). The screen limits it to
  0 to 2; whoever uses the API or the CLI goes over it.
- **Medium, API:** temperature and maximum output do not go back to "inherits the server default" after being defined
  (the write uses `COALESCE`, and there is no way to send `null`). The screen warns and does not pretend to erase. It is
  the same design as the default department, already accepted by the maintainer on 20/11.
- **Medium, configuration:** "inherits the factory default" uses the default of the code. If the server's `poph.toml`
  changed the gates, the screen does not notice.
- **Medium, configuration:** the global switch `[jev].active` and the global configuration of the gates do not appear on
  the screen. An agent with a gate on does not run if the global Jev is off, and the screen does not say that.
- **Low, after 412:** the fields the other person changed keep showing the old value until the page is reloaded. The
  next save does not undo them.
- **Low:** `farewell`, `response_safe`, `g7_action` and `g7_response` only appear as defined or not defined. Editing
  requires a short task.
- **Low:** the effect of each gate on the real turn (with the text model) was not measured here; the proof is of the
  write and the reread, not of the attendant's answer.

## Test chat of the agent (HR-46)

**What the screen does.** The "Test chat" tab (`/orgs/:org/agents/:agent/test-chat`) stopped being "coming soon"
(menu and tab bar). It talks to the agent through the same turn as WhatsApp, in a test conversation with memory reset
(`channel = "test"`, without integration):

- **List and new conversation.** List on the left, most recent first, with a short id, situation (Active or
  Transferred), date and message count. "New conversation" creates a conversation with memory reset
  and opens at once. "Load more conversations" appears when there is a next page.
- **History.** Customer balloons (on the right) and agent balloons (on the left), with the attachments of each message
  (name, size and whether there is extracted text).
- **Sending.** Text, files or both. Enter sends; Shift+Enter breaks the line. Accepted attachments: image (JPG, PNG,
  GIF, WebP), PDF and Office (DOC, DOCX, XLS, XLSX, PPT, PPTX), up to 16 MB per file. A file above that is refused on
  the screen, without calling the API. Empty (without text and without a file) also does not send.
- **Streaming.** The agent text appears as it arrives (each `text` adds a piece, in order). Tools used appear as
  "Using the tool …", the base consulted as "Knowledge base consulted: {N} passage(s)" and the transfer as
  a notice in the balloon. On `end`, the screen rereads the history and shows "Turn concluded" with input and output
  tokens and the total time. `failed` shows the reason; `skipped` warns that the AI did not answer.
- **Cancel.** While the turn runs, the button "Cancel the turn in progress" aborts the connection. The server cancels
  through the connection drop (there is no route of its own). The screen warns "Turn cancelled", says that the message
  stayed recorded and that the answer was not generated, and accepts a message again.
- **Transferred.** A conversation with status `transferred` shows the notice "Service transferred to a person"
  ("service transferred to a person"), blocks the sending and offers "Reopen the AI service in this conversation"
  ("reopen the AI service in this conversation").
- **Changing conversation.** Clicking another conversation in the middle of a turn aborts the turn of the previous one
  (the server cancels) and clears the draft and the attachments. Nothing of the old turn enters the new conversation:
  the answers of a turn are only applied if the conversation is still the one of the screen.

**Routes.** No new route. It uses the five of `docs/reference/api.md` ("Test chat of the Console (HR-22)"): create, list,
history, send (`multipart/form-data` → `text/event-stream`) and reopen.

**How it reads the stream.** The send is a `POST` with a `FormData` body (`text` field when there is text and `file` per
file). The response is read with `fetch` and `response.body`, not with `EventSource` (which only does `GET`). The reader
breaks the stream into `event:`/`data:` frames and delivers each event in order. A frame that arrives split between two
pieces waits for the blank line that closes it. `ping` and comments are ignored.

| Event | What the screen does |
| --- | --- |
| `message` | confirms what was written (nothing more on the screen) |
| `start` | opens the turn (nothing more on the screen) |
| `text` | adds `delta` to the agent balloon |
| `base` | shows the number of excerpts of the base |
| `ferramenta` | shows "Using the tool <name>" |
| `transferencia` | warns in the balloon and, after `end`, the conversation appears as transferred |
| `end` | keeps state, tokens and time; `failed` and `skipped` become a notice |
| `error` | shows the message in the agent balloon |

**Errors and what the screen shows.**

- `409 turn_in_progress`: "This conversation already has an answer in progress" ("this conversation already has an answer
  in progress"). The text and the files go back to the field, because nothing was written.
- `503 turn_unavailable`: "The turn is not enabled on this server" (the model key is missing). Nothing is written; the
  text goes back to the field.
- `400 validation_error` with `details.field` = `file` or `text`: the message of the API appears on the right field; the
  text and the files go back to the field, because nothing was written.
- Network failure or another error before the turn: notice with the real message, and the text goes back to the field.
- `412` on reopening: "The conversation changed elsewhere" ("the conversation changed elsewhere"). The screen rereads the
  conversation (with the new version), and the next "Reopen" sends that version in the `If-Match`. What was typed stays
  on the screen.
- `401` in any call: back to the login, like the other tabs.

**How it reopens.** "Reopen the AI service in this conversation" sends `POST …/reopen` with the `If-Match` of the
conversation version read in the history. Without the header the API answers `428`; the screen always sends it.

**Files the customer sent (HR-46c).** Each customer attachment in the history has buttons with the file name in the
label (for example "View report.png" and "Download report.png"):

- **Ver** ("see", image only: JPG, PNG, GIF, WebP) opens a preview in a window centred over the conversation, without
  leaving it (HR-49b: it used to be a side drawer). The image fits in the modal, up to 80% of the width and of the
  height of the window. It shows "Loading…" ("loading…"), the image or the error with "Try again". `Esc` closes
  and the focus goes back to the button.
- **Baixar** ("download", image, PDF and Office) downloads the file with the name of the `Content-Disposition` header
  (`filename*` in UTF-8; without it, the name of the history).
- **Where it comes from.** `GET …/test-chat/{conversation}/messages/{message}/attachments/{attachment}/content` (HR-46b),
  called by the same HTTP client as the other screens, with `Authorization: Bearer`. Neither `<img src>` nor `<a href>`
  is used, because those tags do not send the header. The bytes arrive as a `Blob`.
- **Errors.** 401, 403 and 404 appear on the attachment line (or in the preview) with the message of the API and "Tentar
  de novo". The conversation continues on the screen. No content of the file enters a console, log or error message.
- **Release.** The `blob:` URL of a download is revoked when changing conversation, when leaving the screen and one
  minute later. The preview uses `data:` (see limits), so there is no URL to revoke.
- **Decisions.** PDF and Office only have "Download": opening in another tab depends on a pop-up blocker and on the
  browser viewer. Changing conversation closes the open preview and does not let an old download response appear in the
  new conversation.

**Files.** `console/src/api/testFile.ts` (path, header name and preview), `console/src/components/PreviewFileTest.tsx`
(the preview) and `console/src/screens/AgentChatTest.tsx` (buttons and release). In `console/src/api/client.ts`,
`requestBytes` makes the `fetch` with the token and returns the bytes.

**Proofs of HR-46c.**

- Console tests: `api/testFile.test.ts` (9) and 8 new cases in `screens/AgentChatTest.test.tsx` (see, download with the
  header name, 403 and 404 with "Try again", `Esc` and focus, a response that arrives after closing the preview,
  changing conversation releasing the URL, leaving the screen releasing the URL).
- Browser (system Chrome, Playwright, real `poph serve`, test database): 19 of 19 checks. Entry through the token;
  "Ver" only on the image; preview with the 240 px image; `Esc` closes and returns the focus; an intercepted 404 shows
  the reason and "Try again" without bringing the conversation down; download of the image and of the PDF with
  sha256 equal to the original; two `blob:` URLs created and revoked when changing conversation; console without image
  base64, PDF text or token.
- HTTP (curl, same server): the `/content` returned the same bytes as the upload (sha256 checked on both sides), with
  `inline` for image and PDF; without a token, 401; valid and nonexistent attachment id, 404.

**Limits of HR-46c.**


- **Medium, image preview:** it uses `data:` because the content policy of the Console allows `img-src 'self' data:` and
  not `blob:`. Using `blob:` requires changing that policy in the server (`crates/poph-server/src/console.rs`), outside
  this front.
- **Medium, PDF and Office:** they only download; there is no viewing inside the screen.
- **Low, large file:** the download loads the whole file into memory (up to 16 MB), without resumption.
- **Low, 404 of the proof:** the 404 of the browser was intercepted in the test (the file was not removed from the
  disk). The 404 of a file removed from the disk was proven in HR-46b.
- **Low, browser warnings:** when a response gives 404, the browser writes a generic warning in the console ("Failed to
  load resource"). It does not bring the content of the file.

**Files the agent sent (HR-46e).** The agent turn shows the files it sent to the customer, with the name, the size and
the state of the send:

- **Where it appears.** In the agent's answer, right below the text, in the list "Files sent by the agent"
  ("files sent by the agent"). When the turn left no text (failed, or ended without an answer), the list appears on the
  "Turn #N" line of the record.
- **State of the send.** "sent" ("sent", it left), "in the queue for sending" ("in the queue for sending", `pending` or
  `sending`) and "failed to send" (`failed`, in red). The state does not block the download: a file
  that failed can still be downloaded.
- **See and Download.** Same buttons as the customer file (HR-46c): "View <name>" for image (preview over the
  conversation, with `Esc` and focus returned) and "Download <name>" for image, PDF and Office, with the name of the
  `Content-Disposition` header.
- **Where it comes from.** Each item of `files_out` of the turn (HR-46d) brings the `file_id`. The download goes out
  through `GET …/agents/{agent}/files/{file_id}/content` (HR-46b), with `Authorization: Bearer` through the same
  HTTP client, and not through `<img src>` nor `<a href>`.
- **When it appears.** The list comes from the read of the history. When the turn ends (`end`), the screen rereads the
  conversation, so the files of the turn that just ended appear soon after. While the turn runs, the answer shows only
  the text.
- **Errors.** The same as HR-46c: 401, 403 and 404 appear on the file line with "Try again". A 404 happens when
  the file left the library or the content disappeared from the disk; the conversation continues on the screen and
  nothing of the content or the path appears in a console or message.

**Files.** `console/src/api/testFile.ts` (origin of the customer and agent file, state label and download),
`console/src/screens/AgentChatTest.tsx` (agent list in the turn and in the turn without an answer). The types of
`files_out` are in `console/src/api/testChat.ts`.

**Proofs of HR-46e.**

- Console tests: `api/testFile.test.ts` gained cases of path, origin and state label; and
  `screens/AgentChatTest.test.tsx` gained 6 cases of the agent file (download with the token and the header name; image
  in preview labelled "sent by the agent"; a send that failed labelled in a turn without text; turn without files without
  a list; 404 with "Try again" without bringing the conversation down; changing conversation releasing the
  download URL).
- Mutation: swapping the `file_id` for the id of the queue item fails 6 tests; file restored and checked with `cmp`.

**Limits of HR-46e.**

- **Medium, long conversation:** the history returns at most 50 turns. A turn outside that window does not appear, and
  neither do its files.
- **Low, failure reason:** "failed to send" does not bring the technical reason, because the queue item does not
  record that cause.
- **Low, large file:** the download loads the whole file into memory (up to 16 MB), as in the customer attachment.

**What the screen does not do (and why).**
- **Preview of the last message in the list.** The listing does not return the text of the last message; the list shows
  the short id, the situation, the date and the count.
- **Why panel, "See why" per turn and the "Test chat ↗" shortcut in the agent header.** Delivered in HR-47 (own
  section, further below).
- **Keyboard shortcuts beyond Enter and the focus on the buttons** (for example Alt+N) did not enter.

**Decisions of this delivery.**

- Enter sends and Shift+Enter breaks the line: it is the default of a chat, and the Send button remains accessible
  through Tab.
- Changing conversation in the middle of the turn **cancels** the turn of the previous conversation. The alternative
  (leaving it running in the background) would leave the operator with no way to cancel and would show events of one
  conversation on another screen. Since the server cancels through the connection drop, nothing stays pending.
- A transferred conversation blocks the sending on the screen (as UX_SPEC §3.6 requires). The server, which already
  refuses an AI answer in that situation, is not changed.
- The list loads the first page of 50 conversations; the others enter with "Load more".

**Files.** `console/src/api/testChat.ts` (contract of the tab, stream reader and `requestFlow`),
`console/src/screens/AgentChatTest.tsx` (screen), `console/src/styles/chat-test.css`. Point adjustments:
`console/src/api/client.ts` (`requestFlow` and the error translation shared with `request`), `console/src/App.tsx`
(route), `console/src/components/TabsAgent.tsx` (tab), `navigation.ts` (menu item), `Trail.tsx` (crumb). Tests:
`api/testChat.test.ts` (6) and `screens/AgentChatTest.test.tsx` (14); the navigation and tab ones (`navigation.test.tsx`,
`Agents.test.tsx`) were adjusted for the new tab and item.

**Proofs.**

- Console tests: 252 in total, all green (`pnpm run testar`, 24 files); 20 are new (14 of the screen and 6 of the stream
  reader).
- HTTP against a real `poph serve` (database `/tmp/hr46`, fake OpenAI-compatible provider with SSE): create (201), text
  with PDF in streaming (`message`, `start`, `text` ×3, `end` with `done`; the PDF text reaches the prompt marked as
  untrusted), history with the attachment `procedimento.pdf` (`extraction_status` ok), second tab in flight (409
  `turn_in_progress`), connection drop (turn `failed`, no answer in the queue), reopen (old `If-Match` = 412, current
  = 200, without = 428), the next message answers, token of another org (403 on history, send and reopen).
- Browser: entry through the login screen, "Test chat" tab, list with the conversations, "New conversation"
  (conversation created and opened with the empty message) and the screen rendered. The send through the screen was
  left pending on the operator's approval (the browser tool asks for approval to send), so the streaming through the
  screen was not seen in the browser; the same path was proven by HTTP above.

**Known limits.**

- **Medium, real transfer:** the transfer was not triggered on the test server (it depends on the G1 deciding, and the
  fake provider does not produce that). Transferred and reopen were proven with a simulated answer in the component
  tests and, on the real server, only the reopen (HTTP, `If-Match`).
- **Medium, streaming through the screen:** the visual path of the streaming and of the cancellation was proven with a
  simulated stream in the component tests; in the browser, only up to the creation of the conversation (see "Proofs").
- **Low, list:** without a preview of the last message and without search; first page of 50.
- **Low, file field:** the native browser selector shows the text in English or Portuguese according to the system
  language ("Choose files", "No file chosen").
- **Low, cancellation message:** the screen says that the answer was not generated; the server does not say the reason
  to the customer (it is the connection drop), so the notice does not include the technical reason.

## Why panel per turn (HR-47)

**What the screen does.** In each agent answer in the test chat the button "See why (turn N)" appears. A turn that
left no answer (failed, was cancelled or did not answer) appears in the record as a line of its own, with the state and
the error recorded, and also has the button. The button opens a side panel over the conversation (`SofaDrawer` of the
design system): focus trapped, `Esc` closes, and the focus goes back to the button that opened it.

The panel shows, in this order:

- **Turn summary:** number, state, start, duration, model tokens (input and output) and cost.
- **Recorded error,** when the turn recorded one.
- **Jev decisions per gate:** the call (questions, how many came from the cache, time, tokens, failure) and, per gate,
  the choice that applied, the choice the Jev gave, the origin, the confidence, the margin over the second option, the
  reason when it fell into the default, and the time and tokens of the batch. G6 review when there was one.
- **Base and catalogue used:** excerpts with title, group, similarity and relevance (the text stays in "Ver o texto do
  trecho" — "see the excerpt text"); products with the price the customer saw.
- **Tools called:** one line per call, in the order in which they happened. Each call shows the name, the round and the
  position (`round 1, call 2` — "round 1, call 2"), and a state label: **Executada** (green, "executed") or
  **Refused, did not run** (orange). The refusal brings the reason (not enabled in
  this agent; unknown tool; invalid argument; failure to execute; went past the call limit in this message; outside the
  scope of this turn). Then duration, arguments and the result that went back to the model; in a refusal, that result
  is the error the model received, with the label "error returned to the model".
- **Times per step:** queue, context assembly, until the first text and total (bars proportional to the total), tool
  rounds, model and end reason.

**Where it comes from.** Only from the read of the conversation that the tab already makes (`turns[]` of `GET
…/test-chat/{conversa}`). No new route. The tool calls come from `tool_calls` (record of HR-47b, in `docs/reference/api.md`);
the list of names in `tools` remains the same and only serves as a reserve for a turn recorded before HR-47b. On opening
the panel, the conversation is reread; if the read fails, the panel shows the error with "Try again" and keeps what
was already on the screen.

**Not recorded today, and the screen says that instead of inventing.** The text of the question sent to the Jev and the
probabilities of each option; the complete structure of the return of each tool (only the text that went back to the
model stays, cut at 1,024 characters); the time of the base search separated from the rest of the assembly; the cut
indication per excerpt; the link to the official source; and the cost (the turn does not calculate cost: `cost_micros`
comes out 0).

**Decisions of this delivery.**

- Zero is not a measurement. Cost 0 becomes "not calculated in this turn", and tokens 0 on
  both sides become "not recorded" (it is the default of whoever did not get to use the model).
- A gate that fell into the default says "the gate default applied; the Jev answer was not used" ("the gate default
  applied; the Jev answer was not used"). The Jev may have answered, but below the threshold or with an option the gate
  does not recognise; the reason appears next to it.
- The time and the tokens of a gate belong to the whole batch. Gates decided in the same batch show the same value, and
  the screen warns about that.
- The panel is modal. While it is open, the conversation stays visible behind, but receives no clicks. The turn in
  progress does not stop: the text keeps arriving and appears when the panel closes.
- A turn without an answer enters the record by the start time, among the messages. The customer message does not keep
  the turn number, so the fit is by the time.
- "Turn N" is the position in the read, which brings at most 50 turns (the oldest first). A conversation with more than
  50 turns does not show the following ones; it is the already existing limit of the history.
- The round appears from 1 ("round 1" is the first answer of the model), because the API counts from 0. Duration zero
  appears as "less than 1 ms" ("less than 1 ms"): the turn measured and rounded down, it is not "not measured".
- A turn recorded before HR-47b (it has `tools` and does not have `tool_calls`) shows only the names, with the note that
  state, reason, duration, arguments and result were not recorded. A turn without a call and without `tools` shows
  "No tool was called in this turn".
- Refused uses the attention tone, the label "Refused, did not run" and the orange side mark: it does not depend on the
  colour alone. Executed uses the success tone.

**Proofs.**

- Tests of the read layer (`api/turnWhy.test.ts`, 21), of the panel component (`components/PanelWhy.test.tsx`, 17) and
  of the page with the "why" (`screens/AgentChatTestWhy.test.tsx`, 5). Console suite: 322 tests in 28 files, all green
  (`console/scripts/test.sh`).
- Mutations, with the file restored and checked with `cmp`: making "0 ms" appear when the time was not recorded fails 1
  test; failing to show the turn without an answer fails 1 test. In HR-47c, showing a refused call as "Executed" fails
  1 component test; swapping the translation of `not_enabled` fails 2 component tests and 1 read test.
- End to end in HR-47c, with a real `poph serve` (own database, token reused from a previous round, fake
  OpenAI-compatible provider asking for `send_file`, which was enabled, and `cart_add_item`, which was not): the
  history brought the two calls with state, reason and the secrets redacted. In the browser, 22 of 22 checks:
  send_file as Executed, cart_add_item as Refused with the translated reason, arguments with `[redacted]`, no
  secret in the panel text nor in the console, `Esc` closes and returns the focus. Capture of the panel shown in the
  chat.
- End to end with a real `poph serve`, knowledge base indexed by the installed embedding model, product and category
  linked to the agent, fake LLM and Jev with fixed choices. The concluded turn showed Jev (G3 answered by the Jev; G5
  by the default, because the answer did not match the candidates), excerpt "Delivery deadline" (group Atendimento,
  similarity 56%), product "Cockroach pest control" (R$ 450,00), the two tools and the times. The cancelled turn showed
  the error and the line of its own in the record.
- Browser (system Chrome, Playwright): 14 checks on screen, including `Esc` with the focus back to the button and no
  sensitive content in the browser console. Captures in `/tmp/hr47/shots/`.

**Known limits.**

- **Medium, data not recorded:** probabilities, text of the Jev question, complete structure of the return of each tool,
  search time separated, cut per excerpt, official source and cost. The screen declares each one.
- **Low, cut text:** arguments and result arrive cut at 1,024 characters; a long JSON appears with `…[truncated]` at the
  end.
- **Low, redaction by field name:** a secret inside a field value with a common name (e.g. a sentence with "my token is…") is not redacted on the write; the panel shows the text as it came. It applies to arguments, which come from the
  model.
- **Low, reason of an invalid argument:** the classification comes from the error message of the tool; changing that
  text in the server changes the classification shown.
- **Medium, Jev:** the proof used a fake Jev with fixed choices. The real Jev was not called.
- **Low, cost:** `cost_micros` is always 0 today; the screen shows "not calculated" until the turn calculates cost.
- **Low, similarity:** the cosine appears in percentage and may be read as a probability.
- **Low, limit of 50 turns** in the read (see above).
- **Low, modal:** the conversation stays inert while the panel is open.

## Instance health (HR-48a, HR-48c)

**What the screen does.** Entry "Instance health" ("instance health") in the menu (SISTEMA group), with the
organisation open in the URL (`/orgs/:org/operation`). The screen answers, in operator language, whether the server is up,
in which version, for how long, how the queues are and how much resource it uses, and which plugins the instance
declares. They are four independent sections: a failure in one does not bring the others down.

- **Server:** situation (up with the databases answering, or up with a database without an answer), server version, time
  up, and the schema version of the conversation database and of the search base. Version `0` appears as "no version recorded yet": the server sends `0` when the file has not been migrated yet (or could not
  be read).
- **Queues and resources, now:** turns waiting in the queue, messages waiting to be sent, conversations with a service in
  progress, agents loaded in memory, memory used by the process and size of the conversation database and of the search
  base.
- **Queues and resources, since the last start-up:** calls to the model, to the Jev and to Evolution, with the number of
  errors of each one, and tokens consumed. They are counters of the current process: they reset when the server
  restarts.
- **Declared plugins (HR-48c):** it lists the plugins the instance declares in `[plugins].integrations`, with the
  situation, the name and the version of each one.
  - **Up:** seal "No ar" ("up"), name, type and version, and the button "See the plugin details <kind>" ("see plugin
    details"). The detail shows name, type, version and the number of configuration and secret fields. It opens through
    the row of the list (click or Enter) and stays below it.
  - **Unavailable:** seal "Unavailable" in text (not only colour), the type and the message of the server. It has no
    detail action, because the query of that type would fail too. The other plugins stay in the list.
  - **Empty list:** it explains that the plugins are declared in `[plugins].integrations` of the configuration. It is not
    an error.

**Where it comes from (routes that already exist, none new):**

| What the screen shows | Route | Token |
| --- | --- | --- |
| Server (situation, version, time up, schemas) | `GET /healthz` | not needed |
| Queues and resources | `GET /metrics` (Prometheus text; the screen reads only the names it explains) | not needed |
| List of declared plugins (HR-48c) | `GET /admin/v1/orgs/{org}/manifests` (HR-48b) | yes (org or global token) |
| Detail of a plugin | `GET /admin/v1/orgs/{org}/manifests/{kind}` | yes (org or global token) |

`/healthz` answers `503` with the same body when a database does not answer; the screen treats both cases as "up", with
the database warning. `/metrics` brings no histograms to the screen: the latency per turn step does not appear here. The
list does not read a secret, program path, arguments nor configuration: only name, version and situation.

**States.** Each section has loading (skeleton), error with the phrase of what happened and "Try again", and empty
(a metric the instance did not publish appears as "not informed" — "not informed" —, never as zero). An error in an
update after already having data keeps the last data and shows the notice "The last update failed" ("the last update
failed"). In the plugin list, the first query shows "Consultando plugins…" ("querying plugins…"), because the server
brings each plugin up on the first request. Messages:

- **401:** the session is no longer valid; sign in again.
- **403:** the token does not reach this organisation.
- **404** (on the server): not found. In the plugin detail, the `404` means "this type has no declared plugin".
- **500 or no connection:** the instance did not answer; "Try again".
- **503 in the plugin detail:** the plugin is declared, but did not answer the connection test.

**Refresh.** It refreshes on its own every 15 s, only with the tab visible (no request loop). The plugin list enters that
cycle: after the first query, it is a memory read. The "Refresh" button does the same at once and disables while a query
is in progress. The text "Updated at HH:MM" ("updated at") warns when the last successful update was.

**What the API still does NOT offer:**

- **Install and remove a plugin:** no route. The screen has no action for that.
- **Force a new read of the manifest:** no route; restarting the server is the path (see limits).
- **Latency per turn step:** it is a histogram in `/metrics`; the screen does not draw it yet.

**Component tests.** `console/src/api/operation.test.ts` (reading of `/metrics` in text, `200` and `503` of `/healthz`,
connection error, `500`; and the plugin list: order, unavailable plugin with and without a message, item without a type
discarded, empty list, `403`) and `console/src/screens/Operation.test.tsx` (health OK and degraded, error in one section
without bringing the other down, "Try again" redoing the query, empty metrics without an invented zero, Atualizar
button, automatic refresh every 15 s only with the tab visible, list with one up and one unavailable without a detail
button, empty list, loading, `403` in the list with "Try again" that recovers, detail opened through the row, detail
with `503`). The fake fetch (`FakeServer`) gained a plain text response for `/metrics`.

**Proofs (HR-48a).**

- `npx vitest run` in the Console: 349 green tests in 30 files (they were 322).
- `tsc --noEmit` clean; `console/scripts/build.sh` generated the bundle and `cargo build -p poph` embedded it.
- Real server (`poph serve`, port 18811, database in `/tmp/hr48a-run/data`, token reused from `/tmp/hr46b` in a 0600
  file, without generating a new credential). Through `curl`:
  - `GET /healthz` → `200`, `{"status":"ok","version":"0.1.0",…,"databases":{"harness":2,"rag":0}}`;
  - `GET …/manifests/eco` → `200` (real plugin-eco, declared in `[plugins].integrations`);
  - `GET …/manifests/whatsapp` → `404 not_found`;
  - `GET …/manifests/quebrado` → `503 manifest_unavailable` (program `/bin/false` declared on purpose);
  - `GET …/manifests/eco` without a token → `401`.
- Browser (system Chrome, Playwright, script `/tmp/hr48a-run/e2e.mjs`): **20 of 20** checks. The menu leads to the screen;
  health "Up, with the databases answering"; version `0.1.0`; search base "no version recorded yet" (`rag.db` was not
  migrated in this installation); metrics without "not informed"; "Refresh" redoes the query; plugin `eco` with name
  and version; `whatsapp` with the `404` explained; `quebrado` with the `503` explained and "Try again"; a blank
  field warns without calling the API. No response outside what was expected: the only non-200 ones were the `404` of
  `whatsapp` and the `503` of `quebrado`. The token does not appear in the browser console. Captures:
  `/tmp/hr48a-run/shots/01-operation-health-metrics.png`, `02-operation-plugin-eco.png`, `03-operation-plugin-quebrado.png`.

**Proofs (HR-48c).**

- `npx vitest run` in the Console: **356 green tests in 30 files**. Of those, 7 are of the plugin list on the screen and
  5 of the API layer. The 5 old tests of "typing the type" left together with the field, because the list is the path
  now; the query by type continues, triggered by the row.
- `tsc --noEmit` clean; `console/scripts/build.sh` generated the bundle (15 files) and `cargo build -p poph` embedded
  it.
- Mutation: treating the `unavailable` situation as `ok` in the API layer fails 3 tests (2 API and 1 screen). File
  restored and checked with `cmp`.
- Real server (`poph serve`, port 18830, database in `/tmp/hr48c-run/data`, with `eco` and `quebrado` declared). Token:
  pair reused from the HR-48a round, without `poph token global`. Through `curl`:
  - `GET …/manifests` (with token) → `200`, `{"items":[{"kind":"eco","name":"Eco (example)","situation":"ok","version":"0.1.0"},{"kind":"quebrado","message":"the plugin of this type did not answer the handshake; …","situation":"unavailable"}]}`;
  - `GET …/manifests` without a token → `401`;
  - `GET …/manifests/quebrado` → `503 manifest_unavailable`.
  - In the response of the list: no occurrence of program path, `secrets`, `config_json`, `arguments` or blob. In the
    server records: no occurrence of the token nor of the hash.
- Browser (system Chrome, Playwright, script `/tmp/hr48c-run/e2e.mjs`): **24 of 24** checks. List with the two items;
  seal "No ar" and "Unavailable" in text; detail button only on the plugin that is up; detail opened through the row and
  through the keyboard (Enter), with the button marked; "Refresh" redoes the list; an intercepted `403` shows the
  explanation and "Try again" recovers the list; no token and no program path in the browser console; no 5xx.
  Captures: `/tmp/hr48c-run/shots/01-list-plugins.png`, `02-detail-eco.png`, `03-after-try-of-new.png`.

**Known limits.**

- **Medium, first query:** the first listing brings each declared plugin up (handshake with a deadline). With many
  plugins, the first response takes the sum of the handshakes; the screen warns "Consultando plugins…". Afterwards, it
  is cache.
- **Medium, updated plugin:** the manifest stays cached for the life of the process. A plugin swapped with the server
  running only appears after restarting the server.
- **Low, failure cached for 30 s:** a fixed plugin remains "Unavailable" for up to 30 s in the list and in the detail.
- **Low, unavailable plugin without a name:** the list shows only the type, because the manifest could not be read.
- **Low, selection:** the button of the open plugin receives `aria-pressed`, but has no visual highlight of its own; the
  detail opens right below the list.
- **Low, list without pagination:** it is configuration of the instance; if someone declares dozens of plugins, the list
  comes whole.
- **Low, proof:** the proof used the example plugin (`eco`) and a program that does not answer (`/bin/false`); a real
  WhatsApp plugin (Evolution) was not consulted in this proof. The clicks were by automation, not by a person.
- **Low, counters:** they reset when the server restarts; the screen says that in the text of the page.
- **Low, reading of `/metrics`:** the screen recognises only the names listed on the screen; a new metric in the server
  does not appear until the screen is adjusted.
- **Low, refresh:** only with the tab visible; on going back to the tab, the next refresh waits the interval of 15 s,
  without updating at once.
- **Low, browser console:** 404s of a resource the browser itself asks for appear (the site icon, `/favicon.ico`, already
  listed in "Missing favicon").
## Design adjustments of revision HR-49 (HR-49b)

The design review with a real render (1280 and 1024 px) produced five corrections. All of them are in the current
Console; none changes a contract nor a route.

- **Agent name in the trail.** `Organisations / <org> / Agents / <agent name> / <tab>`. The name is not a link. The
  agent tab already loads the agent and publishes the name; the trail only uses the name if the id matches the one in
  the URL. Without a published name, it shows "Agent".
- **24 px click target.** Links of the trail and shortcuts of the organisation panel gained a click area of 24 px in
  height, without changing the text.
- **Image preview in a window.** `SofaModal` of size `lg` (760 px) instead of the 520 px drawer. Focus trapped, `Esc`
  closes and returns the focus to the button "View <file>". It applies to the customer attachment and to the agent
  file.
- **Indented arguments and result.** When the text is valid object or list JSON, it comes out with 2 spaces. Each value
  comes out as it was written (`10.50` stays `10.50`). Text cut with `…[truncated]`, free text, broken JSON and a number
  with 16 or more digits come out as they came.
- **Test chat at 1024 px.** Up to 1100 px the conversation column goes to `minmax(180px, 220px)` (it was a fixed 280
  px), and the messages gain width. Up to 1320 px the trail shows only the agent and the tab, and, up to 1100 px, the
  search field of the top bar has 150 px. That way the agent name does not break into pieces.

**Proofs.** Browser script at 1280 and 1024 px (27 checks, all green): trail, click targets, preview (1600×1000 image
limited by the modal), `Esc` and focus, indented arguments and cut text. New component tests: trail with and without
the name, panel formatting (valid, cut, non-JSON) and preview as a dialogue.

**Limits.**

- **Medium, preview width:** the `lg` modal has 760 px. In a 1280 px window the image stays at ~718 px of width, and the
  80% limit only weighs in narrower windows. If a bigger image is wanted, the `xl` size of SofaUI solves it (it exists
  in the component; its width was not measured).
- **Medium, top bar up to 1320 px:** the trail shows only the agent and the tab. Organisation and "Agentes" disappear in
  that range, because the whole trail would cut the names; the full context comes back above 1320 px. If the whole trail
  at 1280 px is preferred, with cut names, it is only a matter of changing that limit.
- **Low, PDF and Office:** they remain download only, as before.

## Exporting and importing the organisation (HR-48e-2)

**What the screen does.** In the operation screen (`/orgs/:org/operation`), the section "Exporting and importing the organisation" downloads the organisation file and rebuilds an organisation from a file. It is the same rule as the
command line (`poph backup`): same format (`poph-backup-org`, version 1) and the same refusals.

- **Export.** Button "Download the organisation file" ("download the organisation file"). The box "Include conversations"
  ("include conversations") comes unticked: without it, the file brings configuration, catalogue, knowledge base and
  library; with it, it also carries messages, turns, attachments and the input and output queues. The download uses the
  name the server sends in the header (`<slug>-backup-AAAAMMDD-HHMM.json`).
- **Import.** Choose a `.json` file (up to 64 MB). The screen shows the name and the size. A file above 64 MB is refused
  on the screen itself and nothing leaves the browser. The button "Import file into this organisation…" ("import file
  into this organisation") opens a confirmation: the import does not delete what already exists in the organisation.
  Only after "Import now" is the text of the file sent. `Esc` or "Cancel" close the confirmation
  without sending anything.
- **Refusal by overwrite (HR-48e-4).** If the import would update rows that already exist in the organisation, the
  server refuses before writing (`409 import_overwrites`) and the screen shows "This import will overwrite what already exists" ("this import will overwrite what exists"): the total of rows, the count per table (operator name) and
  up to 5 examples ("Agents: bia"), with the sentence that **nothing was written**. The button "Sobrescrever e
  importar" ("overwrite and import") is the explicit authorisation: only it resends the file with `?overwrite=true`,
  and the refusal disappears when the import passes. "Cancel" removes the refusal from the screen without sending
  anything. No call is made on its own: the refusal only appears after the confirmation of the import, and the resend
  only after the click on the button. A name conflict (`409 conflict`) does **not** show that button: there is no way to
  authorise it.
- **Result of the import.** It shows whether the content was written, the total of rows (new and updated), a table by
  table with the rows that changed (operator name, not the technical one) and two notices when they fit:
  - **Secrets to type again:** integration that arrived without the secret. The file never carries a secret; the message
    asks for the secret to be typed again in the Integrations tab of the agent.
  - **Search ready** or **Imported, index pending:** if the embedding model is installed, the knowledge base and the
    products become searchable at once. Without the model, the content enters, the index stays pending and the message
    points at the reindexing through the command line. A pending index is **not** an error.

**Where it comes from (routes that already exist, none new):**

| What the screen does | Route | Observation |
| --- | --- | --- |
| Download the file | `GET /admin/v1/orgs/{org}/backup` (without query) or `?with_conversations=true` | attachment; name from `Content-Disposition` |
| Send the file | `POST /admin/v1/orgs/{org}/backup/import` | raw `application/json` body with the text of the file; the org of the path is the destination |

Every call carries the session token. The send is a JSON text, not multipart.

**Errors, by the code (never by the message of the API):**

| Code | What the operator sees | Try again? |
| --- | --- | --- |
| `400 invalid_backup` | "Invalid file" ("invalid file"): it is not a valid backup of this installation; with different versions, it says both | no |
| `409 conflict` (import) | "Import refused", with up to 5 conflicts and "and N more", and "Nothing was written" | no |
| `409 import_overwrites` (import) | "This import will overwrite what already exists": tables, total and examples; button "Overwrite and import" | through the authorise button |
| `409 backup_incomplete` (export) | a library file is not on the disk; the export does not come out halfway | no |
| `413 payload_too_large` | "File too large" ("file too large"): it passes 64 MB; nothing was written | no |
| `403` | the token does not reach this organisation | yes |
| `404` | the organisation no longer exists | no |
| `401` | session ended (back to the login) | no |
| `5xx` or no connection | server error or server down | yes |

The conflicts are what the server lists: the server text has Markdown backticks, which the screen removes, and the
technical name of the table comes out with the operator name ("`product_categories`" becomes "Product categories").
When there is no conflict, the message does not repeat itself.

**States and refresh.** The section does nothing on its own: exporting and importing are explicit actions. The 15 s
refresh of the operation screen neither downloads nor uploads a file, and the section does not query the API on
opening. While it exports or imports, the button is in loading and the text says not to close the screen (on the
import).

**Accessibility.** Fields with a label and a hint; the confirmation is a dialogue with trapped focus, `Esc` cancels and
returns the focus. Loading and result are announced (status region); an error is announced as an alert and does not
depend on colour.

**Proofs.**

- Component tests (fake fetch, `console/src/components/ExportImportOrganization.test.tsx`, 21 tests; the overwrite
  refusal (HR-48e-4) enters in those 21): export without and with conversations (query and header name); download of
  `backup_incomplete` without "Try again"; server error on the export with "Try again" that redoes it; nothing
  triggered on mounting; import with success (file text in the body, `content-type: application/json`, report, table,
  secret and index ready); pending index without treating it as an error; `409` with the list and "nothing was written";
  `400` with the versions; `400` without the raw text of the API; `413`; `403` with "Try again" that sends again; a
  file above 64 MB refused before the send; `Esc` and "Cancel" without a send; the confirmation explains that it does
  not delete.
- Tests of pure functions (`console/src/api/backup.test.ts`, 17 tests): paths (query only with conversations), 64 MB
  cap, table names, conflict texts and the translation of each error code.
- `console/src/screens/Operation.test.tsx`: the section appears in the operation screen and the automatic refresh
  neither downloads nor sends anything.
- Real server (`poph serve`, ports 18860 and 18861/18862, databases in `/tmp/hr48e2-run`, with the token of the pair
  reused from `/tmp/hr48c-run`; `poph token global` was not run). Browser script `/tmp/hr48e2-run/script/e2e.mjs`: **28
  of 28** checks. It covers:
  - export without conversations (format, version, origin; without history tables) and with conversations
    (conversations, messages, turns and queues);
  - in the exported file: zero occurrences of blob path, of blob block, of encrypted secret and of the planted secret
    value, and zero of the administrative token;
  - conflict: import of the file of the origin into the empty destination of the same instance → "Import refused",
    list and "nothing was written"; destination counts equal before and after;
  - file cut in the middle → "Invalid file", without raw text, destination without anything;
  - 1024 px: no horizontal scroll;
  - clean instance: import with success (16 new rows, agents, products and departments in the destination), pending
    index with a notice (model missing in this instance) and the repetition with "0 new" and equal counts;
  - file with an integration of a stored secret → notice "type again" with the Integrations tab;
  - origin unchanged; no 5xx response; token outside the browser console.
  - Captures in `/tmp/hr48e2-run/shots/`: `01-export-1280.png`, `02-conflict-1280.png`, `03-invalid-1280.png`,
    `04-conflict-1024.png`, `probe-secret-1024-viewport.png` (the two notices at 1024 px).
- Data set of the proof: the origin was created in instance A importing the proof file of the CLI
  (`/tmp/poph-cli-backup-origin-1115409/backup.json`, with conversations and an integration of a secret). That import is
  the import route itself; no data was written straight into the database.

**Limits.**

- **Medium, memory on the export:** the whole file is assembled in the memory of the server and then in the browser. An
  organisation with a big library takes long and weighs; there is no download in parts.
- **Medium, memory on the import:** the file (up to 64 MB) is read whole in the browser and sent as text. The blobs go
  in base64, so the send is ~33% bigger than the bytes of the file.
- **Medium, conflict refuses everything:** a single resource with the same name in the destination prevents the whole
  import. There is no partial merge.
- **Medium, same file in two organisations of the same installation:** the import is refused (409), because the ids of
  the file already exist. Restoring into a clean installation works.
- **Low, pending index:** the screen only warns. Reindexing requires the command line (`poph kb reindex` and
  `poph product reindex`); there is no button for that.
- **Low, the file is not encrypted:** the content of the library and of the attachments goes readable in the file. Keep
  it with restricted permission.
- **Low, the file is not checked before the send:** the screen does not read the origin organisation of the file before
  the confirmation; what the file says appears only after the send (in the report or in the error).
- **Low, download:** the temporary URL of the file is revoked 1 s after the click. In a browser too slow to start the
  download, that may fail; it was not seen in the proof.
- **Low, proof with the model:** in this round the proof server did not have the embedding model, so the "Search ready"
  state was proven only by the component test, not on a real server.
- **Low, clicks:** all of them were by automation, not by a person.
- **Proof of the overwrite refusal (HR-48e-4):** real server on port 18903, database in `/tmp/hr48e4-run`, with the token
  pair of `/tmp/hr46b`. Script `/tmp/hr48e4-run/script/prova.mjs`: **28 of 28** checks, at 1280 and 1024 px. Export
  without and with conversations through the button; the old file resent after changing the name of an agent → refusal
  with the table (4 rows), examples and "Nothing was written", and the name stayed changed; "Overwrite and import" →
  report and the name went back to the one of the file. No 5xx response. Captures in `/tmp/hr48e4-run/shots/`
  (`01-export-1280.png`, `02-refusal-1280.png`, `02-refusal-1024.png`, `03-report-1280.png`,
  `03-report-1024.png`).

## Inbox, internal chat and Web Push (INB-03 to INB-11)

The Inbox is part of the normal shell: the navigation item `inbox` (`shell.navInbox`) opens
`/orgs/:orgId/inbox` and carries the unread counter. The legacy `/orgs/:orgId/matrix` route is a redirect to the
channels screen; the Inbox itself never reads the Matrix module.

### Session and roles

- The Console signs in with an external identity when `[ui].login_url` is set (`GET /admin/v1/ui-config` publishes
  `login_url`, `return_param` and `token_param`), or with the administrative token pasted in the login screen. The
  token stays in memory and in `sessionStorage`; `401` ends the session, `403` shows the error of the call.
- `roles` from the identity become a level by the same mapping the server uses: `viewer` is `read`, `operator` and
  `service` are `write`, `manager`, `admin` and `owner` are `admin`. The screen uses `canWrite` and `canAdmin` from
  `console/src/session/access.ts`; the server is the one that enforces the level.
- A `viewer` sees the Inbox and the history, may mark read and has no composer or assignment action. A manager sees
  the assignment control and the member management; an operator sees only the conversation they may answer.

### Inbox list (`/orgs/:orgId/inbox`)

- Scopes `all`, `queue` and `mine` map to no filter, `queue=true` and `assignee=me`; the channel, department, unread
  and search controls map to `channel`, `department`, `unread` and `q`. The request uses `sort=recent` and a page of
  40; there is no infinite scroll beyond the page.
- Each row shows the customer (name or phone), the channel, the department, the last activity and the owner kind:
  `human-you`, `human-other`, `ai`, `queue` or `closed`.
- Loading, empty, filtered-empty and error are distinct states; `403` from visibility shows the denied state instead
  of an empty list. The conversation opens at `/orgs/:orgId/inbox/:conversationId`.

### Conversation (`/orgs/:orgId/inbox/:conversationId`)

- The timeline brings the messages with `author_id`, `author_name`, `origin` and the signed URL of each attachment;
  the agent messages carry the `AGENTE IA` tag next to the configured agent name.
- The control strip exposes takeover, handback, assign, close and reopen according to the conversation status and the
  actor level; each action is disabled while the request runs. The composer sends
  `POST …/conversations/{id}/messages` with a `client_message_id` generated for the attempt, so a retry is
  idempotent, and the selected attachments as `attachment_ids`.
- `useOrgEvents` keeps the conversation current: `message.created` appends, `conversation.updated` and
  `assignment.changed` refresh the header and the controls, `read.updated` refreshes the unread counter. The hook
  reconnects with backoff and resumes from the last `seq` through `Last-Event-ID`.
- Opening the conversation marks it read with `POST …/read`; a `viewer` may do it too. The page keeps the read marker
  of the actor, not a global state.

### Internal chat (`/orgs/:orgId/inbox/internal` and `/…/internal/:conversationId`)

- The list shows the internal conversations of the actor; each row renders `last_message.text` (the normalized
  preview, at most 160 characters) as the preview and `unread` as the badge, so a conversation that was never
  opened already shows its last message. The opened thread overrides the preview, and a live event keeps the
  current preview until the debounced refetch brings the new `last_message`; the generic "New message" marker
  only appears while a conversation has no preview at all. A row with messages never falls back to the meta line
  ("Group · N participants").
- The badge is seeded from the item's `unread`; internal events with `seq <= event_seq` are the history replayed
  by the feed and are ignored for the badge, the pending flag and the list refetch. A live event increments the
  badge, and the refetch of the list is one trailing request per burst (500 ms), not one request per event.
- Names come from `participants[].display_name`, `last_message.author_name` and the `actors[]` of
  `GET …/members`, with the session name keyed by the actor `user:<sub>`; a colleague without a known name falls
  back to the short id. The new conversation modal creates a direct or group conversation with the actors of
  `GET …/members` and the organization departments.
- The thread shows the author name, merges the history with the `message.created` events and renders the participant
  changes as system lines from `conversation.updated`. The participants drawer adds participants, lets the actor leave
  and removes a participant when the actor created the group or is a manager; a direct conversation only offers leave.
- The internal chat lives in the same shell and the same styles as the Inbox conversation, without the customer
  header, without an agent tag and without the takeover/handback controls.

### PWA and Web Push

- `console/public/manifest.webmanifest` and `console/public/sw.js` are served by the Harness with the Console; the
  service worker caches the shell and receives the push event. The app is installable and has no native build.
- `main.tsx` registers the service worker at boot. `enablePush` in `console/src/api/push.ts` reads
  `GET …/push/key`, asks the browser for the permission and sends the subscription (`endpoint`, `p256dh`, `auth`) to
  `POST …/push/subscriptions`; `enabled: false` leaves push off. `disablePush` calls
  `DELETE …/push/subscriptions/{id}` and unsubscribes the browser. The screens of this round do not expose a push
  toggle; the helper is ready for the settings screen of a later round.
- The notification body is the department and the channel only; the title is "New message" or "New assignment". The
  customer name and the message text never enter the notification. Clicking it opens
  `/orgs/{org}/inbox/{conversation}`.
- With `[matrix]` absent from the server configuration the Inbox and the PWA work exactly the same; the Channels
  screen is the only place that mentions the optional Matrix/Element integration, and it reads the org state with
  `connected: null` when the instance has no module.

## Directory extension (USERS-11)

People management is a self-contained Console extension under `console/src/extensions/directory/`.
The core does not import the screens: `main.tsx` builds the registry through `registerDirectoryExtension`
and hands it to `ExtensionProvider`, which decides whether the extension is active at runtime.

**Activation.** The protected contributions exist only when `GET /admin/v1/ui-config` returns
`pop_auth: true` **and** the session is human (`session.kind === "human"`). With `pop_auth: false`, with a
local administrative token, or while the runtime config is still loading, the Company tab, the Users deep
link and the Team drawer slot are not registered; the rest of the Console behaves as before. The Users tab
is `adminOnly`, so it follows the same Admin/Owner rule as Access; the Team picker follows the existing
manager-level department permission.

**Contributions**

| Kind | Path or id | Element |
|---|---|---|
| Public route | `/invite` | `AcceptInvitationScreen` |
| Company tab | `users` | `UsersTab`, rendered at `/orgs/:orgId/empresa/users`, right after Access |
| Team drawer slot | `directory-people` | `DepartmentPeoplePicker`, inside the department drawer while editing |

The Company tab label comes from the active locale (`directoryCompany.tabLabel`): the registry is rebuilt
when the language changes, so the tab switches between the English and Portuguese labels in place.

**Public invitation route.** `/invite` is the Console path behind `POP_AUTH_PUBLIC_INVITE_URL`. The e-mail
link is `<base>#<token>`: the screen reads the token from the fragment, erases it from the address, and
validates it server-side through `/v1/directory/invitations/preview`. The route is registered with
`public: true` and mounted outside `SessionGate`, so it renders without a session and never redirects to
the login when the link opens. When the flag is off, the directory API refuses the invitation and the
screen shows its disabled state; it does not read directory data. A local token session also keeps the
protected directory UI, deep link and drawer slot out.

**Language catalogs.** The three feature dictionaries are registered as domains in both locales:
`directoryCompany`, `directoryAccept` and `directoryTeam`, in `console/src/i18n/{en-US,pt-BR}/`. Their
keys are mirrored by the catalog parity test, and the shared `translate("directory….key")` path works like
the other domains.

**Proof.** `console/src/App.test.tsx` covers the deferred flag load, flag off, a token-only session with
`pop_auth: true`, the human admin tab order (Users right after Access), the Users deep link, the public
`/invite` route with and without the flag, and the Team drawer slot for a human manager.

## POP Flow extension (PF-09)

POP Flow is a separately built React module served from `/_pop-flow/`; the Console never bundles it. The
opt-in flag is `[ui].pop_flow` and reaches the Console through `GET /admin/v1/ui-config` as `pop_flow`.

**Activation.** The flag off is the default and means no manifest request, no account exchange, no capability
request and no rail item. The flag on still requires an account-mode human session and an organization in the
session. The Console then fetches the uncached manifest, validates `abi: 1`, the build id and a same-origin entry
below `/_pop-flow/assets/` ending in `.js`, exchanges the human session at `/v1/auth/flow-access` and reads the
POP Auth tenant from the exchange answer or from the credential `org_id` claim. It asks the capability at
`/v1/pop-flow/orgs/{tenant}/capabilities`; a response that names a different tenant is the typed `TENANT_MISMATCH`
denial, never a silent disabled state. The rail item and `/orgs/:orgId/flows` exist only when the manifest and the
tenant capability are compatible. The module bundle is imported only when the route renders.

**Host ABI.** `mount(element, host)` returns `{ update(nextHost), unmount() }`. The host gives the module the
active POP Auth tenant as `orgId`, plus locale, theme, route, capability, navigation, the shared assistant slot,
one request callback and the optional focus mode. Navigation stays on the Harness organization route
`/orgs/:orgId/flows` and `/orgs/:orgId/flows/:draftId?panel=…&block=…`, while every module request uses the
tenant. The callback prefixes `/v1/pop-flow`, injects the Flow credential, refuses absolute URLs, other tenants
and methods outside `GET`, `POST`, `PUT` and `PATCH`, and renews the credential once after `401` only while the
renewed credential keeps the same tenant. The credential never enters the DOM or a configuration value.

**Containment.** Manifest failures, wrong MIME, incompatible ABI, denied capability, exchange denial and mount
errors render a localized state inside the Console shell; a deep link does not redirect to the home screen. The
unavailable state exposes the typed reason (`TENANT_MISMATCH`, `TENANT_DENIED`, `UPSTREAM_DENIED` and the existing
codes) in `data-pop-flow-reason`. The module unmounts on organization switch and logout, the previous organization
credential is discarded, and the contextual slot closes the assistant panel while the module holds it and restores
it on release.

**Focus mode.** `host.focusMode.claim()` returns the release that gives the content width back. While a claim is
held the rail renders collapsed and the module keeps the whole content width, with the topbar, the footer and the
rest of the shell untouched; the rail itself stops toggling. The Console keeps the count of claims, so two claims
need two releases, a repeated release is a no-op, and the module leaving the route releases whatever it left
behind. The rail comes back to the state it had before the claim — expanded stays expanded, collapsed stays
collapsed — and the forced state never writes `poph-console.rail`; the member is optional, so a module that never
claims it, or a module disabled or unavailable, changes no layout. `console/src/extensions/popFlow.test.tsx`
covers the flag off, the exchange and tenant capability gate, the typed tenant denial, the tenant divergence,
lazy loading, deep links, wrong MIME, incompatible ABI, organization switch, logout, request scoping,
stale-tenant renewal, the assistant slot and the focus-mode claim and release.

`console/src/extensions/registry.test.tsx` covers the public-only registry left for a token-only session.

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

- The Console is served by the `poph serve` binary itself, at `/` (HR-38). In development, Vite proxies the API to the
  local server, so that the origin is the same as the embedded build.
- The binary embeds the files and serves the root `/`. The bundle path is absolute, so as not to break on a deep route
  (`/orgs/<id>`).
- SofaUI declares `react` and `react-dom` as peers: the configuration deduplicates the two, so that there is a single
  copy at runtime.
- The component tests run in jsdom. The SofaUI CSS is imported by the components; Vitest treats it as an empty module,
  and the test looks only at behaviour and accessibility (role, label, keyboard).
- Modern pnpm only runs a dependency build script with explicit authorisation. Today the only one that needs that is
  `esbuild` (native binary of Vite), allowed in `allowBuilds`.

## OpenAPI client

`console/src/api/schema.d.ts` is **generated**, never edited by hand:

```bash
cd apps/pop-harness && bash console/gen-api.sh     # do `poph openapi`
bash console/gen-api.sh --url http://127.0.0.1:7480
```

`console/scripts/verify-api.sh` regenerates it in a temporary folder and compares it with the versioned file — it is the
"client up to date" check of `scripts/ci.sh`. With `console/node_modules` installed it runs **offline**; without it, it
declares itself skipped so that the CI of a clean clone does not depend on the network.

## Decisions of this delivery

1. **pnpm**, like the rest of the monorepo, with its own `console/package.json` (outside the workspace of
   `apps/frontend`, which has its own).
2. **SofaUI by local folder** (`file:../../frontend/packages/sofa-ui`): the Console consumes the `dist` of the package
   that is already versioned in the monorepo; no copy of a component in the Console.
3. **Fonts copied** to `console/public/res/fonts` (12 WOFF2 files, 232 KB). The CSS of SofaUI uses the absolute path
   `/res/fonts/...` (HR-05) and the library was not changed; copying leaves the bundle and the binary self-sufficient,
   without depending on `apps/frontend` at build time.
4. **Embed without a new dependency**: `build.rs` + `include_bytes!` instead of `rust-embed`, because the Rust build
   continues without Node and without network.
5. **Explicit chaining**, not automatic: `cargo build` does not call `pnpm`. Whoever wants the Console in the binary runs
   the Console build before — the CI does that when `node_modules` exists.
6. **Component test with Vitest + Testing Library + jsdom** (HR-39a), all in `devDependencies` of
   `console/package.json` and in the versioned `pnpm-lock.yaml`. No global system package: `pnpm install` in `console/`
   is the only step that asks for the network.

## Deviations from the UX_SPEC (`console/UX_SPEC.md`)

| Spec | What was done | Why |
|---|---|---|
| Routes `/v1/...` and `POST /v1/auth/verify` | `/admin/v1/...`, validation by `GET /admin/v1/orgs` | The real contract of the server is `/admin/v1` (PRD §8.1) and there is no token verification route; the contract does not change in this round. |
| Editable "endpoint URL" field in the login | Instance address only displayed | The Console is served by the binary itself: the origin is always the one of the instance that delivered it. |
| Scope selector (Global / per org) in the login | Scope derived from the token prefix | The server decides the scope by the token; asking the operator would be asking for a choice they do not control. |
| `401` **and** `403` drop to the login | Only `401` drops; `403` shows the error of the call | `403` is a valid token without scope for that resource — dropping the session would hide the cause. |
| Button "+ Create First Organisation" in the empty state | Implemented in HR-39a, together with the organisation CRUD | It was a dependency of the management screen; now that it exists, the empty state leads to the creation through the same form. |
| 240 px sidebar with long labels | 232 px since HR-61 (the 48 px top bar crosses the screen and the menu starts below it), with future items showing "coming soon" on the second line | A truncated label ("Health o…") is noise; the second line preserves the width, and the 232 px measurement is the one of the approved drawing (D1/D2). |
| Category with `slug` and product count in the column | Only name and description | The category API has no `slug` nor product count; the screen does not invent what the contract does not return. |
| Department with a readable `ID` (`dep_general`) | The API id (UUID) is not shown in the list | The contract returns a UUID; the readable identifier does not exist in the server. |
| Category deletion in the dialogue | It exists, with product and agent counts and confirmation with `force` (HR-39b, round 2) | In the first version the API deleted the products without confirmation; the API started requiring `force`, like the CLI and the organisation. |
| Product deletion with cart items: "Delete anyway" as a button (request of HR-42g) | Extra confirmation (tick box) in the same dialogue, which appears after the `409` with the count | It follows the design of the category deletion (HR-39b). A second delete button would create another destructive path; here the typed name keeps applying. |
| "Real-time" prompt preview | The preview is the markdown of the last saved version, with "Refresh preview" | The server only composes the markdown when it writes (`POST`/`PATCH`); there is no preview route. Reassembling the text on the screen would contradict the rule that the preview comes from the server. |
| `VersionConflictModal` with side-by-side diff, "copy draft" and "forced overwrite" | Banner in the form with the reread and the current version; the draft stays and the operator saves again | The contract has no forced overwrite (`PATCH` requires `If-Match`; `POST` with an existing record is `412`), and there is no diff to show: the stored structured data is not displayed side by side. |
| Agent tabs all functional, with `Alt+1`…`Alt+7` | "Instructions" (HR-40), "Knowledge base" (HR-41), "Files" and "Routing" (HR-43) and "Integrations" (HR-44) enabled; Model/Jev appears disabled | The others are the HR-45 onwards deliveries; a shortcut to a tab that does not exist would promise what there is not. |
| "Products" tab inside the agent (`#products`) | Products screen in the context of the organisation (`/orgs/:id/products`), with the "Agents that offer it" column in read mode | The catalogue belongs to the organisation: a product has no link with an agent (the agent links categories). In the agent tab, the same list would appear repeated for each agent. The maintainer's decision applies, and it asked for the organisation context. |
| Agent header with "Test chat ↗" | Without the button | Test chat is HR-47. |
| `PATCH /v1/orgs/:org/agents/:id/instructions` | `PATCH /admin/v1/orgs/:org/agents/:id/instructions/current` | Real contract (`docs/reference/api.md`). |
| Base: index metrics (indexed chunks, 384d int8, chunker version) | Panel with the state the API allows knowing: "not verified", `index_warning` notice, reindex report | The administrative API exposes no state route nor index count; `poph kb status` reads that **offline**. Showing invented numbers would be worse than saying what is missing. |
| Reindex returns `202` with polling every 2s | Synchronous `POST` with a wait notice and spinner; the report appears on completion | The real contract answers only when the synchronisation ends (`docs/reference/api.md`). |
| Routes `/v1/orgs/:id/knowledge-bases` and `…/items` | `/admin/v1/orgs/:id/knowledge` and `…/knowledge/{group}/items` | Real contract of the server. |
| "1000ch" counter in the editor | Live `N / 1000 characters` counter, validated before and after | The limit exists in the server (`LIMIT_CONTENT_ITEM`), so the number is real. |

## Known limits

- **Deletion of a product in a cart is refused without `force`** (solved in HR-42f and HR-42g): the API refuses with
  `409` when there are cart items and only deletes with `?force=true`; the screen sends `force` after the extra
  confirmation. Measured by HTTP: `409` with `cart_items: 2` and `carts: 1`, `GET` afterwards with `200`;
  with `force=true`, `200` and `GET` with `404`. A product without a cart leaves without `force`, as before. The CLI keeps
  requiring `--force` always (conscious divergence, recorded in HR-42f).
- **A text of its own for the price is not distinguished from the calculated one on the read** (medium, contract): the
  API returns only the text in force; the screen treats the price change as "go back to calculating" so as not to leave
  the old value. A text of its own that the operator wants to keep has to be typed again after the change.
- **Automatic price with a thousands separator** (solved in HR-42b): the server formats `R$ 8.900,00` and `R$ 2.450,00`.
  Only the text typed by the operator comes out as it was typed.
- **A cart that cites the deleted product** (low): the cart item loses the reference to the product and keeps the stored
  price (measured in the test database in HR-42g: empty `product_id`, price `45000` kept). The screen does not read a
  cart through the administration API, so the count comes only from the `409` refusal. The effect on the quote the
  customer sees (name "product removed from the catalogue") was not tested in the turn.
- **Search index does not update without the embedding model** (medium, in this environment): every creation, change and
  deletion returns `index_warning`, and the screen warns. The agent search only changes after the reindexing. Tested here
  with the model missing; with the model installed, I did not measure.
- **Filters over the whole list in the browser** (medium, above hundreds of products): the screen downloads every page
  of the catalogue before filtering. With many products, the first load takes longer.
- **Agent count reads up to 200 agents** (low): and it counts agents of any situation, including inactive ones, because
  the screen does not read the agent situation for that column.
- **No editable product-agent link** (low, by design): the screen only shows which agents see the product. Changing that
  means changing the category linked to the agent, which is the task of the agent tab (HR-43 to HR-46) and of the CLI.

- **Departments and categories: list without pagination** (medium, above 200 records): the screen asks for `limit=200`
  and ignores the cursor, as in the organisation list. The agent count also reads only the first 200.
- **Product listing refuses `limit`** (medium, server defect, outside this delivery): `GET /products` with `limit`
  answers `400 invalid_request` (the reading of `limit` together with `all` in the `QueryProducts` of
  `crates/poph-server/src/api/products.rs` fails). The screen works around it by paginating only with `cursor`. The API
  consumer and the CLI were not checked against that; the right thing is to fix the route and cover it with a test.
- **Category deletion does not update the agent version** (low): whoever loses the category keeps the same version; an
  agent form opened before does not receive `412`. Same effect as the department, measured in round 2 (`version` 2 before
  and after).
- **The deletion count reads one agent at a time** (low): the screen reads the detail of each agent of the org to know
  whether it uses the category. With many agents, the dialogue takes longer to open.
- **An org token does not edit its own organisation through the screen**, although the API allows it (`docs/reference/api.md`:
  PATCH "global; org on its own"; measured: the change passes with an org token). That is why the text of HR-39a that
  says the server answers 403 in that case is wrong (low, inherited from HR-39a).
- **Department deletion does not update the agent version** (low): the agent that loses the department keeps the same
  version; an agent form opened before does not receive 412.
- **Missing favicon** (low): the server does not serve `/favicon.ico`; the browser records 404 in the console. It does
  not affect the screen.
- **Copy:** every interface string comes from the i18n catalogue (`console/src/i18n/`); a new screen adds its keys to both locales.
- **Partial operation** (HR-48a, HR-48c, HR-48e-2): the health screen, the plugin list and exporting/importing the
  organisation exist; cluster, migration and installing or removing a plugin remain outside. What is missing is in the
  sections "Instance health (HR-48a, HR-48c)" and "Exporting and importing the organisation (HR-48e-2)".
- **The bundle is a copy at build time**: swapping the Console requires `pnpm build` and recompiling the binary; there is
  no hot reload in the production server.
- **`node_modules` is not versioned**: a clean clone needs the network once to install.
- **Organisation list without pagination on the screen** (medium, above 200 orgs): the screen asks for `limit=200` and
  ignores the cursor; above that, the surplus does not appear until the search screen arrives.
- **Retention is a free field in days** (low): the Console writes `config.retention_days` and does not know plan limits;
  outside the range accepted by the server, the error appears on the field itself.
- **Deletion has no "undo"** (medium, by design): the confirmation by slug is the only lock; what is deleted does not
  come back.
- **The component test does not cover the real `poph serve`** (low): the integration proof is by curl/script against the
  running server; the component test uses a fake `fetch`.
- **The browser back button does not trigger the notice** (medium, when navigating): the guard covers internal links,
  the organisation selector, closing/reloading the page and `Ctrl+S`. The browser back button changes route without going
  through the guard; the draft is lost. `BrowserRouter` does not have `useBlocker` (it belongs to the data routers) and
  migrating the router was not of this task.
- **The preview does not follow the draft** (medium, when editing): it shows the saved text until the next save; the
  notice in the panel says that. Seeing the markdown of what is on the screen would require a composition route without
  writing, which does not exist.
- **The preview was never edited by hand** (low): the screen sends only `structured`. The contract accepts pure
  `markdown` (`derived_from_json = false`), but that shape has no editor in the Console — whoever needs it uses the CLI
  (`--markdown-file`). When saving through the screen, a manual markdown is replaced by the composed one.
- **Agent list without pagination** (medium, above 200 agents): `limit=200`, without a cursor.
- **No agent CRUD** (medium, by scope): creating, editing and deleting an agent remains in the CLI/API until the task of
  its own; the list only selects.
- **Local validation is minimal** (low): it requires the assistant name and a rule in every principle; the rest is
  validated by the server (V1 tools) and comes back on the screen as an error of the section.
- **`flow_steps` and `scope.handoff` are preserved, without an editor** (low): the form exposes neither flow steps nor
  transfer reasons; what came from the server goes back intact on saving.
- **A tool outside V1 appears as a notice and needs to be switched off** (low): if an old record brings an unknown name,
  the screen shows the notice and the server refuses the write while it is on.
- **Tool defaults of a new record** (low): `consultar_base` and `buscar_produto` come on; the operator switches off what
  they do not use. There is no "agent template" to choose.
- **Index state only from a write or reindexing** (medium, when operating the base): the API has no status route, so a
  fresh load of the screen shows "not verified" even with the index up to date. The real state stays in `poph kb status
  --offline` (CLI). A `GET …/knowledge/status` route would solve it; today it does not exist.
- **Reindexing blocks the tab until the answer** (medium, big catalogue): the `POST` is synchronous; with a lot of
  content the browser waits for the server. There is no queue nor monitoring by polling, because the contract does not
  offer it.
- **Groups: one detail read per group** (low): to mark the link with the agent, the screen reads each group (`GET
  …/knowledge/{id}`). With many groups that becomes N+1 requests; the contract does not return the agents in the listing.
- **Excerpt count of the group only on opening/deleting** (low): the group list does not show the count; it exists in the
  deletion dialogue (it paginates to the end) and in the header of the excerpt column.
- **Excerpt order is a free number** (low): the screen accepts an integer (including negative) and the server does not
  validate a range; a tie is resolved by id.
- **No "source" field** (low): the item created by the screen is always `source_type = manual`; there is no editor for
  content imported from a file.
- **Local index without the embedding model** (medium, in the current environment): without the model installed, every
  write that tries to synchronise returns `index_warning` and `reindex` answers `503 embedding_unavailable`. The screen
  explains, but search and reindexing do not work until the model is installed.

## Internationalization of the Console (i18n)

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
