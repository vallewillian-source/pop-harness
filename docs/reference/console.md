# POP Harness web Console

Administrative Console of POP Harness: an SPA in React + TypeScript, served **by the `poph serve` binary itself**
at the root `/`. There is no customer screen here: it is an internal tool for management and
operation (UX_SPEC in [`console/UX_SPEC.md`](../../console/UX_SPEC.md)).

This page is the operator reference: how to run the Console, its route service and runtime configuration,
authentication and scope, and each screen. Developer rules for the Console code (API layer, build, OpenAPI
client and internationalization) are in [Console development](../contributing/console-development.md).

## Running it

Prerequisite: Node >= 22 and `pnpm` (the monorepo uses pnpm; the Console stays outside the workspace of
`apps/frontend`, with its own `package.json`).

```bash
cd apps/pop-harness/console
pnpm install # the only step that needs the network
pnpm dev # http://127.0.0.1:5199, with a proxy to the API at 127.0.0.1:7480
```

In development Vite proxies `/admin`, `/healthz` and `/metrics` to the local `poph serve`, so the origin is the
same as the embedded build and there is no CORS anywhere.

For the Console inside the binary:

```bash
cd apps/pop-harness/console && pnpm build # generates console/dist
cd apps/pop-harness && cargo build -p poph # build.rs embeds dist in the binary
./target/debug/poph serve # Console at http://127.0.0.1:7480/
```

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
 one that loads. The Console document keeps `Referrer-Policy: no-referrer`. Without `logo_url`, the login screens
 use the POP Harness lockup (dark and light variants), the sidebar uses the POP Harness square seal and the tab
 icon is the POP Harness favicon. With `logo_url` set, the login screens use it and the tab icon and the sidebar
 seal use the bundled square seal of the configured brand, so a configured installation keeps its own icon. The
 PWA manifest icons stay the POP Harness icons.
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
- **Configured UI modules.** Each `[[ui.modules]]` entry (see [`configuration.md`](configuration.md#console-customization-ui))
  adds a `/orgs/:orgId/<route>` route to the shell and, once discovery is ready for the active
  organization, a rail item after the built-in items — or inside the Management group when the entry sets
  `section = "management"`. Discovery follows the module-host contract in
  [`../guides/console-modules.md`](../guides/console-modules.md): manifest under the configured assets
  prefix, capabilities under the configured api prefix with the session bearer (the module never
  receives the token), one session refresh and re-probe on an organization mismatch, then the mount.
  The rail item appears only for a ready module whose capability is `enabled`; a direct URL to a
  module that is not ready renders the contained host state (loading, unavailable, denied, disabled
  or mount error, with a retry where one applies) from the generic `navigation.module*` strings in
  both locales. With no module configured, the Console performs no module request and the rail and
  routes are unchanged.
- **Product text.** `product_name`, `help.text` and the link labels are product text: they are rendered verbatim and
 stay out of the Console translation catalogue, so switching language does not translate them.
- **Default language.** The Console resolves its language once at boot from the stored explicit choice, then from
  the browser languages, then `en-US`. When `ui-config` arrives, a valid `[ui].default_locale` replaces that
  automatic choice unless the person already chose a language with the toggle. See
  [`configuration.md`](configuration.md#console-customization-ui) for the full order.

## Platform adapters

`console/src/platform/index.ts` is the only Console module that reads browser globals such as `window`,
`document`, `localStorage`, `sessionStorage` and `import.meta.env`. `platform()` exposes `storage`,
`sessionStorage`, `appFocus`, `documentLanguage`, `navigateHard`, `download`, `fetch`, `streamFetch`, `apiBase`
and `authBase`; each default delegates to the browser exactly as the Console did before, so the web behaviour
is unchanged. `configurePlatform(overrides)` replaces only the supplied adapters. The Console itself never
calls it; another host, such as the mobile app importing the shared Console modules, configures the adapters
once at startup before rendering.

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

## First-run setup (browser)

The Console guides a first installation to a working answer from the browser. It is a layer over the current
screens: the existing hero, steps, cards and activity stay underneath the Home page.

- **Who sees it.** Only a session whose scope is **global** (`pophg_…` token, or an external identity the
 scope rule above treats as global) calls `GET /admin/v1/instance/model` and `POST /admin/v1/orgs/example`.
 An org-scope session — for example a `poph_…` token or a person with only company access — never calls
 those routes and sees neither **Connect a model** nor the first-run choices. If the server refuses a
 call anyway with `403`, the flow is hidden and the screen continues.
- **When it appears.** A model counts as configured when the effective `url_base` and `model` are non-empty and
 `has_key` is true. `403`, `409 managed_mode_required` (server not started with `poph serve --managed`) and a
 network failure on `GET /admin/v1/instance/model` hide the flow silently and leave the current screens
 working; in that situation the model continues to be configured through the environment or `poph.toml`.
- **Landing on an empty server (`/orgs`).** A global-scope session with no organization sees **Set up your
 server**: **Connect a model** while the model is not configured, then **How do you want to start?** with
 **Try the example company** and **Start from scratch**. **Start from scratch** opens the current **New
 company** form (the same screen and fields as before). On Home (`/orgs/:id`) the **Connect a model**
 card appears at the top while the model is not configured; once configured, the two choices appear only
 when the organization has no assistant yet. **Start from scratch** there opens the current assistant wizard
 (or the Agents list for a read-only session). With an existing assistant, Home keeps its normal hero,
 steps, cards and activity.
- **Connect a model.** The form has the provider address (`url_base`), the model (`model`) and the API key
 (`api_key`, optional, password field). The key is never prefilled: a saved key becomes a placeholder and an
 empty field keeps it (the value is omitted from the request); a typed value replaces it. A field whose
 `*_read_only` flag is true is disabled and shows its origin (`poph.toml` or an environment variable).
 **Test** posts the typed candidate to `POST /admin/v1/instance/model/test` and maps the stable state to its
 own catalogue text — `ok_with_tool`, `ok_without_tool`, `no_connection`, `key_refused`, `model_not_found`,
 `invalid_configuration`, `provider_error`, `invalid_response`, plus a generic text for an unknown state.
 The raw provider `message` and `detail` are never shown. **Save** sends `PUT /admin/v1/instance/model`,
 shows **Applying the change. The server restarts in a few seconds.** and polls `GET` until `applied` or
 `reverted`. A transient failure while the server restarts is ignored until the 30 s deadline; after that
 the card shows **The server did not come back** with **Check again**, which resumes the poll. `reverted`
 shows the sanitized reason stored by the server. `applied` refreshes the Home data (capabilities included).
 `PUT` errors are mapped on the screen: `read_only_field` marks the field read-only with its source,
 `validation_error` puts the message on the field, `reload_in_progress` asks to wait, and
 `managed_mode_required`, `403` and network failures become a banner. Every result uses `role="status"` or
 `role="alert"` through `SofaBanner`, and field errors are linked with `aria-describedby`.
- **Try the example company.** It calls `POST /admin/v1/orgs/example` (a `201` creates the company; a `200`
 with `created: false` returns the existing one without duplicating anything), reads the agent with
 `GET /admin/v1/orgs/{id}/agents`, stores the returned `suggested_questions` and opens the agent's **Test**
 tab directly (`/orgs/{id}/agents/{agent}/test-chat`). Errors keep the screen and let the operator try again.
 When `index.notice` is present, the test tab shows the pending-index warning and the reindex commands.
 The test tab lists the three suggested questions in the API order above the composer (and in the empty
 state); clicking or pressing Enter/Space sends the question, creating a test conversation when none is
 open. The reason panel (**Why →**) continues to exist only in this test tab, never in Inbox conversations.
- **States without `--managed`.** Outside managed mode the three instance-model routes answer
 `409 managed_mode_required`; the Console hides the setup as described and the model is configured through
 `.env`/environment or `poph.toml`.

## Screens

- `/login` — administrative token or external identity token, with a storage notice and a clear error.
- `/orgs` — organization list with a loading state (table skeleton), empty and error with "try again" ("try
 again"). On an empty server a global-scope session first sees the first-run setup ([First-run setup](#first-run-setup-browser)).
- `/orgs/:org_id` — organization summary (slug, situation, version, retention, creation).
- Global shell: navigation rail with an organization selector, top bar with a trail, environment, instance health
 and sign-out; `?` opens the list of shortcuts.

Creating, editing and deleting an organisation is described in [Organisations](#organisations-create-edit-and-delete). The sections below describe each screen in turn.

## Organisations: create, edit and delete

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

## Departments and categories: screen and write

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

### Category deletion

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
with `400`** (a server defect, see [Limitations](#limitations)): that is why the screen does not send `limit` on that route, and the page
has the default size of the server.

The agent count in the departments column comes from one read of the agent list; if it fails, the column shows
`agents: —` and the department list goes on normally.

## Agents and the Instructions tab

![POP Harness Console: the agents list and the Instructions tab of an agent](../images/console/console-instructions.png)

New routes: `/orgs/:org_id/agents` (list) and `/orgs/:org_id/agents/:agent_id/instructions` (tab 1 of the agent).
`/orgs/:org_id/agents/:agent_id` without a tab redirects to Instructions. The rail enables "Agentes" when there is an
open organisation and the trail starts showing `Organisations / <org> / Agents / Instructions`.

**Agent list** — `GET …/agents`. Selection and reading only: there is no create/edit/delete of an agent in the Console,
and the empty state says where to create today (`poph agent create` or the API). Situation, default department (name
resolved by `GET …/departments`) and version appear in the table.

**Instructions tab** — structured form on the left and a compact, collapsible preview of the saved markdown as a
secondary side card:

- **Layout:** on wide screens (above 1180 px) the preview is a narrow side card that sticks near the top of the
 viewport; at 1180 px and narrower it moves below the form. It starts collapsed and expands through its "Show full
 text" toggle ("Collapse preview" brings it back); the full markdown stays in the DOM for assistive technology and
 the body scrolls when expanded. On a clean screen the save state is a quiet status line; the sticky action bar
 appears only when there are unsaved changes.
- **Reading:** `GET …/agents/{id}/instructions/current`. `404` means that the agent has no instructions yet: the
 screen opens with the defaults of the contract and already fills the assistant name with the agent name. Knowledge
 base and catalogue come enabled by default; the other tools do not.
- **Writing:** `POST …/instructions` when it does not exist (the expected version is `0`), `PATCH
 …/instructions/current` with `If-Match: <version read>` when it exists. The body sends **only `structured`**; the
 server composes the markdown and returns `markdown` + `version`, which the screen adopts.
- **Preview:** it is the `markdown` the server returns — the Console never reassembles the text. "Refresh preview" rereads the server; with a pending edit, the preview shows the last saved version and its caption says that.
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

## Knowledge base of the agent

Route `/orgs/:org_id/agents/:agent_id/knowledge-base`, in tab 2 of the agent. The rail leads to the agent list; the
trail shows `Organisations / <org> / Agents / <agent name> / Knowledge base`.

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

## Product catalogue

Route `/orgs/:org_id/products`, in the rail (item "Products", under "Management") and in the trail (`Organisations / <org> /
Products`). There is also a "Products" card in the organisation panel. The screen stays in the context of the
organisation, and not inside the agent (see [Deviations from the UX_SPEC](../contributing/console-development.md#deviations-from-the-ux_spec)).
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
 lose the reference to it. The deletion is in two steps, described below.

**Deletion in two steps.** The screen does not know beforehand whether the product is in a cart (the
administration API has no cart read), so the first attempt goes **without `force`**:

1. Without a cart: the API deletes, the screen closes the dialogue, refreshes the list and shows the index notice when
 it comes. No extra confirmation appears.
2. With a cart: the API refuses with `409 conflict` and **deletes nothing**. The screen keeps the dialogue open, shows
 the reason as the API returned it and, in plain language, the count that came in the `409`: "This product is in N items of M carts. Deleting leaves those items as 'product removed from the catalogue', with the price already recorded." Only then does the extra confirmation appear **"Delete anyway: N cart items stay as 'product removed from the catalogue'"** ("Delete anyway: N cart items stay as 'product removed from the catalogue'").
 Ticked and with the name typed, the button "Delete product" sends `?force=true` and concludes.

The design follows the one of the category: the extra confirmation stays in the dialogue itself, with the name
still typed, and there is no second button. Deviation recorded in [Deviations from the UX_SPEC](../contributing/console-development.md#deviations-from-the-ux_spec). An error that is not `409` (for
example `404`) appears as it came and the dialogue does not close; `Esc` closes without deleting.

**Price as the customer sees it.** The API always returns the calculated text (`R$ 8.900,00`), and does not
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
| Delete | `DELETE /admin/v1/orgs/{org}/products/{id}` (without `force`, see [Limitations](#limitations)) |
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

## Agent files and Routing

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
 `jev_json.handoff_situations` of the agent, which is what the engine reads today (see [Deviations from the UX_SPEC](../contributing/console-development.md#deviations-from-the-ux_spec)).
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

## Agent integrations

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

### Plugin form

**The form comes from the plugin, not from the Console.** When choosing (or opening) a type, the screen reads
`GET /admin/v1/orgs/{org}/manifests/{kind}` and draws `FormSchema` with the `configuration` and the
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

### WhatsApp: pairing, state and disconnection

In the integration of `kind = whatsapp`, the panel of the screen uses the three admin routes. Before, the tab declared that the API did not have them; now it operates for real.

**Connect wizard: assistants, team members and no assistant.** The Channels connect wizard
(`/orgs/:org/channels/whatsapp/connect`) step 1 ("Who will handle this WhatsApp?") lists the active assistants, then
a "Team members" group, and last "No assistant" with a neutral icon and no assistant avatar (`aria-pressed`, same
radio card). The "Team members" group lists the people from `usePeople(orgId)` (`src/hooks/usePeople.ts`, the
contributed people source with `/members` fallback): member avatar (`SofaAvatar identity="members"`), name and the
email only when the source provides one (the directory source maps no email). An empty or failed people list hides the
group entirely, including its header. With more than six people, a `SofaSearchField` above the group filters by name
or email case-insensitively and accent-insensitively (`normaliseSearch`); the search resets when the step is left and
re-entered. Selecting a person deselects the assistant or "No assistant", hides the department selector (a member-owned
channel refuses `department_id`) and shows the summary `"Conversations go to {name}'s Comigo, with no automatic
reply."`. The URL parameter `owner=user:<id>` is written immediately and `agente`/`department` are removed; selecting
an assistant or "No assistant" clears `owner`. Opening the wizard with `owner=user:<id>` preselects that person when
they are in the people list; an owner known only from an existing member-owned integration of the organisation is
kept with the name from `personNameFallback(actorId)`; an unknown owner is ignored and removed from the URL, and the
first active assistant is selected. Selecting "No assistant" shows the department select with the organisation's
active departments, preselects the only one when a single active department exists, and keeps "Next: Connect device"
disabled until a department is chosen while active departments exist. With no active department the channel is created
without `department_id`. The default remains the first active assistant. When the organisation has no active
assistant and no people, the empty state ("No active assistant") keeps "Create assistant" and adds the secondary
action "Connect without an assistant", which opens step 1 with "No assistant" selected.

The URL carries `owner=user:<id>` (member), `agente=none`, `department=<id>` and `integration=<id>` after creation, so
reloading resumes step 2 or 3 without creating another integration. Step 2 creates the channel through the
organisation route: `{kind: "whatsapp", status: "active", owner_actor_id: "user:<id>", config_json: {}}` for a team
member (no `agent_id` and no department), `{kind: "whatsapp", status: "active", agent_id: null, config_json:
{department_id}}` for "No assistant", and `agent_id` from step 1 for an assistant; QR generation, pairing by number,
state and disconnect use the organisation-level routes. An API `422 department_required` appears as the step error.

**Intent and integration authority.** "Connect WhatsApp" and "Another number" open the wizard with ?novo=1.
Reconnect opens ?integration=<id>&passo=2 and change device opens ?integration=<id>&passo=2&trocar=1; `agente=` and
`owner=` are optional preselections for step 1. With `from=team`, finish and cancel return to Team
(`/orgs/:org/users`; the header and finish labels name Team); without it they return to Channels. Steps 2 and 3
use exactly the integration
named by `integration=<id>` and never pick a channel by assistant. Without `integration`, step 2 always creates a new
integration through the organisation route (`owner_actor_id` from step 1, `agent_id` from step 1, or `agent_id: null`
plus the department for "No assistant"), writes `integration=<id>` into the URL with `replace`, and holds a
per-attempt lock so StrictMode and reload create only one. A freshly created integration shows its own QR even when
the assistant already has a connected number, and the live state check that skips to step 3 applies only to an
`integration=<id>` from the URL (not when trocar=1).

**Step 1.** Each active assistant card shows its connected numbers formatted with `formatPhone`: "Already uses {phone}"
for one number or "Already uses {phone} and {n} more" for several. When the selected assistant already has a connected
number, an informational banner says "This assistant will also handle the new number." With `integration=<id>`, step 1
shows the integration's assistant, team member or "No assistant" (and department when it exists) for reading only;
changing the owner is done from the number panel, not in this wizard.

**Duplicate number (best-effort UI).** After the live state reports the current integration `connected` and returns a
`phone`, the wizard compares its normalized digits with every other `connected` WhatsApp integration of the same
organisation, including member-owned integrations. On a match it stops polling, hides the QR and pairing code, and
shows a danger alert (`role="alert"`) titled "This number is already in use" with "{phone} is already connected to
{channel}. Each number can have only one assistant." The channel name is the assistant name, "No assistant" for a
channel without owner, or "{name}'s WhatsApp" (pt-BR "WhatsApp de {name}") when the holder is owned by a team member,
with the name from `usePeople` and `personNameFallback(owner_actor_id)` as fallback. The actions are "Disconnect this
number" — deleting a session-created integration through the organisation `DELETE`, or calling the WhatsApp disconnect
route for an existing `integration=<id>` — and "Go to Channels"; both return to Channels and refresh the organisation
integrations. A new QR is announced through a polite live region.

**Cancel, back and discard.** Cancel, step-2 Back and the header Back on a session-created integration that was never
connected open the "Discard this connection?" confirmation; confirming calls the organisation `DELETE` (which also
cleans the Evolution instance) and returns to Channels or, with `from=team`, to Team (`/orgs/:org/users`). A
connected integration is never deleted by these paths.

The duplicate check is limited to the current organisation's integration list: a number connected in another
organisation cannot be detected without a server-side API, and this scope keeps the server unchanged (no
`pairing_rejection`, no `409 whatsapp_number_in_use`, no unique index and no schema change). Two instances may still be
connected briefly until the operator disconnects the new one from the alert.

Step 3 for a channel without an assistant has no simulation. It shows the real test card ("Use another phone and send
a message..."), the button "Open Conversations" linking to `/orgs/:org/inbox?department=<id>`, the summary with
assistant "None", status "Receiving messages · no automatic reply" and the department, and the inbound-not-configured
warning when it applies. Step 3 for a member-owned channel also shows the real test card without simulation, says the
messages go to the member's Comigo with no automatic reply, and "Open Conversations" links to
`/orgs/:org/inbox?scope=mine` (the owner's "Mine" scope, no department filter); the summary shows the person, status
"Receiving messages · no automatic reply" and no department row, and the inbound-not-configured warning names the
member's Comigo.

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
| list (organisation channels) | `GET /admin/v1/orgs/{org}/integrations?limit=200` |
| show (organisation channel) | `GET /admin/v1/orgs/{org}/integrations/{id}` |
| create (channel) | `POST /admin/v1/orgs/{org}/integrations` (body `{kind, status, agent_id, owner_actor_id, config_json}`) |
| delete (organisation channel) | `DELETE /admin/v1/orgs/{org}/integrations/{id}` |
| list (agent) | `GET /admin/v1/orgs/{org}/agents/{agent}/integrations?limit=200` |
| create (agent) | `POST /admin/v1/orgs/{org}/agents/{agent}/integrations` (body `{kind, status}`) |
| reread (after `412`) | `GET /admin/v1/orgs/{org}/agents/{agent}/integrations/{id}` |
| change situation | `PATCH /admin/v1/orgs/{org}/agents/{agent}/integrations/{id}` with `If-Match` |
| plugin manifest | `GET /admin/v1/orgs/{org}/manifests/{kind}` |
| delete | `DELETE /admin/v1/orgs/{org}/agents/{agent}/integrations/{id}` |
| generate QR | `POST …/integrations/{id}/whatsapp/qrcode` with `If-Match` (optional body `{number}`) |
| live state | `GET …/integrations/{id}/whatsapp/state` |
| disconnect | `POST …/integrations/{id}/whatsapp/disconnect` with `If-Match` |
| generate QR (org) | `POST /admin/v1/orgs/{org}/integrations/{id}/whatsapp/qrcode` with `If-Match` (optional body `{number}`) |
| live state (org) | `GET /admin/v1/orgs/{org}/integrations/{id}/whatsapp/state` |
| disconnect (org) | `POST /admin/v1/orgs/{org}/integrations/{id}/whatsapp/disconnect` with `If-Match` |

**Version conflict:** the configuration writes (`PATCH`) and the two WhatsApp ones require `If-Match`; without it `428
precondition_required`, old version `412 version_conflict` with `details.current_version`. On the `412` the screen
rereads the integration, starts using the current version and keeps what the operator chose (situation or panel), with
the same message as the other tabs. The two WhatsApp routes **do not raise the version**: `connection_state` is an
execution state, not an edit.

**Panel errors** appear with the real message, operation hint and code, among them: `409 whatsapp_not_configured`
(integration without an Evolution instance declared in the server configuration), `503 evolution_unavailable`
(without a key or service down), `409 integration_not_whatsapp`, `502 evolution_refused` and `502 evolution_without_qr`.

**What the API still does NOT offer:** nothing that this tab consumes. The configuration through a form generated from
the manifest left the drawing board (manifest route and `config_json`/`secrets` accepted) and is on the
screen. A type without a declared plugin remains without a form — it is the case of `whatsapp`, which
operates through Evolution and is created with type and situation only.

### Channels with several numbers

When the organization has two or more WhatsApp integrations, the Channels card (`/orgs/:org/channels`) shows one
row per number. Each row carries the formatted number, the connection state, the owner chip and its own **Manage**
and **Disconnect** actions; **Another number** stays in the footer and the single-number hint appears only with
exactly one number. The owner chip comes from the `owner` union of `channelData` (`{kind: "agent", agent}`,
`{kind: "member", person}` or `{kind: "none", department}`), derived from the integration's `owner_kind` and
`owner_actor_id` (falling back to `agent_id` for older payloads): an assistant channel keeps the clickable assistant
chip that opens its knowledge base; a member-owned channel shows a member chip with `SofaAvatar identity="members"`
and the member name resolved from `usePeople` (`personNameFallback` when the person is missing); a channel without an
assistant or owner shows the warning chip "No owner" and the **Choose owner** action, which opens the WhatsApp
drawer for that channel. The department label stays when the integration has a department. The same owner rule
applies to the single-number details row (`Answered by`) and to the mobile summary line. On narrow screens the
per-row actions move into the row's `···` menu. The Advanced view lists one technical line per WhatsApp number
(integration id, formatted phone, owner and raw state) and its owner column shows the assistant name, the member name
or "No owner", and inspects that integration.

- **Unfinished connection:** a WhatsApp integration without a phone, not connected and without conversations shows
 "Unfinished connection" with **Continue** (the same ?integration=<id>&passo=2 route as reconnect) and **Discard**
 (confirmation, then the organisation `DELETE`; it also removes the Evolution instance). It is not counted as connected
 in Home.
- **Duplicate connected number (best-effort UI):** when another connected WhatsApp integration of the organization
 has the same normalized digits, each involved row shows the danger warning "This number is already in use" naming the
 other channel and the **Disconnect this number** action; the warning follows the connect wizard wording and keeps
 both channels in the list until the operator disconnects one. The holder search covers every connected WhatsApp
 integration of the organization, member-owned channels included; a member holder is named "{name}'s WhatsApp"
 (pt-BR "WhatsApp de {name}") with the member's resolved name, "No assistant" stays for an assistant-less holder, and
 **Disconnect this number** acts only on the row's own integration.
- **Disconnect dialog:** names the formatted number and states that the other numbers keep working. The first bullet
 follows the owner: assistant, member (naming the person, without assistant wording) or assistant-less.
- **Answered by in the panel:** the "Answered by" select lists the active assistants, the team members from
 `usePeople` (with the current member owner kept even when missing from the list, shown with a member avatar and name)
 and "No assistant" (with the organisation's active departments when choosing it). It previews the effect on ongoing
 conversations, and saving a change of owner opens a confirmation explaining where the conversations go. A member
 selection hides the "Auto answer" switch and the department field, and never sends `status`; member channels have no
 automatic reply and no department. Saving sends the organisation `PATCH` with `If-Match`: `{owner_actor_id}` for a
 member, `{agent_id}` for an assistant, and `{agent_id: null, config_json: {department_id}}` for "No assistant"; on
 `412 version_conflict` the panel rereads the integration, adopts the fresh version and warns, keeping the operator's
 choice for the retry.
- **Home:** Home counts only connected integrations, so unfinished connections stay out; member-owned connected
 channels count as connected and appear in recent activity with the member's name and avatar (from `usePeople`, with
 `personNameFallback`), while assistant and assistant-less channels keep their existing activity. Several connected
 numbers of the same assistant appear as separate channel activities without duplicating the assistant.

## Model and Jev of the agent

**What the screen does.** The "Model and Jev" tab (`/orgs/:org/agents/:agent/model-jev`) is available. It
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

## Test chat of the agent

**What the screen does.** The "Test chat" tab (`/orgs/:org/agents/:agent/test-chat`) is available
(in the menu and tab bar). It talks to the agent through the same turn as WhatsApp, in a test conversation with memory reset
(`channel = "test"`, without integration):

- **List and new conversation.** List on the left, most recent first, with a short id, situation (Active or
 Transferred), date and message count. "New conversation" creates a conversation with memory reset
 and opens at once. "Load more conversations" appears when there is a next page.
- **Suggested questions.** When the agent's Test tab is opened from **Try the example company**, the three
 `suggested_questions` returned by the API appear in order (the list lives in the tab's `sessionStorage`
 and in the navigation state). Choosing one sends it as a customer message, opening a test conversation
 when there is none.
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
- **Closed.** A conversation with status `closed` shows the normal composer. Sending a message reopens it and
 the AI answers; when the first `message` event reports `reopened: true`, the screen shows the notice
 "Conversation reopened. The AI will reply." above the log, until the next send or conversation change.
- **Changing conversation.** Clicking another conversation in the middle of a turn aborts the turn of the previous one
 (the server cancels) and clears the draft and the attachments. Nothing of the old turn enters the new conversation:
 the answers of a turn are only applied if the conversation is still the one of the screen.

**Routes.** No new route. It uses the five of `docs/reference/api.md` ("Test chat of the Console"): create, list,
history, send (`multipart/form-data` → `text/event-stream`) and reopen.

**How it reads the stream.** The send is a `POST` with a `FormData` body (`text` field when there is text and `file` per
file). The response is read with `fetch` and `response.body`, not with `EventSource` (which only does `GET`). The reader
breaks the stream into `event:`/`data:` frames and delivers each event in order. A frame that arrives split between two
pieces waits for the blank line that closes it. `ping` and comments are ignored.

| Event | What the screen does |
| --- | --- |
| `message` | confirms what was written; with `reopened: true` it shows the reopened notice above the log |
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

**Files the customer sent.** Each customer attachment in the history has buttons with the file name in the
label (for example "View report.png" and "Download report.png"):

- **Ver** ("see", image only: JPG, PNG, GIF, WebP) opens a preview in a window centred over the conversation, without
 leaving it. The image fits in the modal, up to 80% of the width and of the
 height of the window. It shows "Loading…" ("loading…"), the image or the error with "Try again". `Esc` closes
 and the focus goes back to the button.
- **Baixar** ("download", image, PDF and Office) downloads the file with the name of the `Content-Disposition` header (`filename*` in UTF-8; without it, the name of the history).
- **Where it comes from.** `GET …/test-chat/{conversation}/messages/{message}/attachments/{attachment}/content`,
 called by the same HTTP client as the other screens, with `Authorization: Bearer`. Neither `<img src>` nor `<a href>`
 is used, because those tags do not send the header. The bytes arrive as a `Blob`.
- **Errors.** 401, 403 and 404 appear on the attachment line (or in the preview) with the message of the API and "Tentar
 de novo". The conversation continues on the screen. No content of the file enters a console, log or error message.
- **Release.** The `blob:` URL of a download is revoked when changing conversation, when leaving the screen and one
 minute later. The preview uses `data:` (see [Limitations](#limitations)), so there is no URL to revoke.
- **Decisions.** PDF and Office only have "Download": opening in another tab depends on a pop-up blocker and on the
 browser viewer. Changing conversation closes the open preview and does not let an old download response appear in the
 new conversation.

**Files the agent sent.** The agent turn shows the files it sent to the customer, with the name, the size and
the state of the send:

- **Where it appears.** In the agent's answer, right below the text, in the list "Files sent by the agent"
 ("files sent by the agent"). When the turn left no text (failed, or ended without an answer), the list appears on the
 "Turn #N" line of the record.
- **State of the send.** "sent" ("sent", it left), "in the queue for sending" ("in the queue for sending", `pending` or
 `sending`) and "failed to send" (`failed`, in red). The state does not block the download: a file
 that failed can still be downloaded.
- **See and Download.** Same buttons as the customer file: "View <name>" for image (preview over the
 conversation, with `Esc` and focus returned) and "Download <name>" for image, PDF and Office, with the name of the
 `Content-Disposition` header.
- **Where it comes from.** Each item of `files_out` of the turn brings the `file_id`. The download goes out
 through `GET …/agents/{agent}/files/{file_id}/content`, with `Authorization: Bearer` through the same
 HTTP client, and not through `<img src>` nor `<a href>`.
- **When it appears.** The list comes from the read of the history. When the turn ends (`end`), the screen rereads the
 conversation, so the files of the turn that just ended appear soon after. While the turn runs, the answer shows only
 the text.
- **Errors.** The same as for the customer file: 401, 403 and 404 appear on the file line with "Try again". A 404 happens when
 the file left the library or the content disappeared from the disk; the conversation continues on the screen and
 nothing of the content or the path appears in a console or message.

**What the screen does not do (and why).**
- **Preview of the last message in the list.** The listing does not return the text of the last message; the list shows
 the short id, the situation, the date and the count.
- **Why panel, "See why" per turn and the "Test chat ↗" shortcut in the agent header.** It has its own section below.
- **Keyboard shortcuts beyond Enter and the focus on the buttons** (for example Alt+N) did not enter.

## Why panel per turn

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
…/test-chat/{conversa}`). No new route. The tool calls come from `tool_calls`;
the list of names in `tools` remains the same and only serves as a reserve for a turn recorded by older versions. On opening
the panel, the conversation is reread; if the read fails, the panel shows the error with "Try again" and keeps what
was already on the screen.

**Not recorded today, and the screen says that instead of inventing.** The text of the question sent to the Jev and the
probabilities of each option; the complete structure of the return of each tool (only the text that went back to the
model stays, cut at 1,024 characters); the time of the base search separated from the rest of the assembly; the cut
indication per excerpt; the link to the official source; and the cost (the turn does not calculate cost: `cost_micros`
comes out 0).

## Instance health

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
- **Declared plugins:** it lists the plugins the instance declares in `[plugins].integrations`, with the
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
| List of declared plugins | `GET /admin/v1/orgs/{org}/manifests` | yes (org or global token) |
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
- **Force a new read of the manifest:** no route; restarting the server is the path (see [Limitations](#limitations)).
- **Latency per turn step:** it is a histogram in `/metrics`; the screen does not draw it yet.

## Design adjustments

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

## MCP tab (Company → MCP)

Route `/orgs/:orgId/empresa/mcp`, admin-only (`OrgAdminOnly`): a read-level user does not see the
tab and the route renders the forbidden state. The tab is the Console surface of the MCP settings
contract in [`api.md`](api.md); the operator guide is
[`../guides/mcp.md`](../guides/mcp.md).

- **Status** — enable switch for the organization (disabled while the instance switch
  `[mcp] enabled` is off), endpoint URL with copy button, protocol versions and server version.
- **Toolsets** — one toggle per toolset with read/write counts and flags (sends to customers, may
  incur model cost, destructive). An enabled toolset with write tools also shows a secondary
  "Allow writes" switch with a short hint: off hides and denies the write tools of that group; a
  disabled toolset hides the writes switch and is saved with writes off. Changes apply on save.
- **Safety** — the external-action policy (`confirm_when_supported`, `always_confirm`, `off`) and
  the rate/upload limits in effect.
- **MCP keys** — list filtered by `audience=mcp`, create with label and level (`read`, `write`,
  `admin`; the secret is revealed once, with a copy setup for the chosen client), and revoke behind
  a confirmation dialog. Keys never work on the REST API.
- **Connect a client** — snippet tabs for Claude Code, Codex, Cursor / VS Code, Claude Desktop
  (stdio bridge) and curl, with a link to the MCP guide.
- **Recent activity** — the last 50 `via=mcp` audit rows (tool, key, outcome, status), loaded on
  open and refreshed on demand.

Saving uses the version read (`PUT …/mcp`): a `409` version conflict keeps the typed values and
offers a reload, like the other Company tabs. Unsaved changes guard navigation away from the tab.

## Exporting and importing the organisation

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
- **Refusal by overwrite.** If the import would update rows that already exist in the organisation, the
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

## Contacts screen and the channel contacts modal

The navigation item `contacts` (first section, after Channels) opens `/orgs/:orgId/contacts`: the org contact list
by default, or one channel's list through the grouped source picker modal (the **Organization** group first, then
**Channels** for each visible channel with the `contacts` capability). Each channel option displays the integration
icon and type, formatted WhatsApp number from `primary_identifier`, owner role and name from `owner_kind` and
`owner_display_name`, and `connection_state`; the active option carries a straight vertical indicator bar, and a
personal line replaces its label with "My WhatsApp" so private labels are not exposed. The directory groups rows into
letter sections (`#` for numbers and symbols first, then `A`–`Z`) beside the `#` + `A`–`Z` letter index rail (click,
drag, and `ArrowDown`/`ArrowUp`/`Home`/`End` keyboard navigation). The table shows picture, name and origin (green
WhatsApp icon, neutral fallback for non-WhatsApp kinds, muted "No known origin" when empty, and `+N` for extra
origins with a full accessible label) at 50 rows per page. Source, search, page and the open contact live in the URL
(`integration_id`, `page`, `contact_id`); browser back closes the details modal. A direct link to an invisible
contact shows "Contact not found". The search field suppresses the native WebKit cancel icon so only one clear button
appears.

Each channel card or row that appears in the contacts sources also gets a **Contacts** action opening the channel
modal (`SofaModal` `xl`): a letter-grouped list on the left (sticky letter, draggable `#` + A–Z index with a bubble,
keyboard navigation, only visible rows in the DOM) and the details on the right; below 780 px one column at a time
with Back. The modal header shows the integration origin label, sync state and, to who may write, **Sync**.

Details (the same in both places) follow a fixed hierarchy: identity (picture, name, formatted phone with copy
button), actions (**New conversation**), **Origins** (icon and label, name used in each visible channel, first/last
contact dates), **Contact information** (note, email, website, description — empty fields omitted; only `http(s)`
websites become links, in a new tab with `rel="noopener noreferrer"`), **Recent conversations** (up to five visible
conversations), and the updated-at footer. **New conversation** opens the start dialog (rich channel radio list with
formatted line identifier, owner and connection state; ineligible or disconnected channels disabled with the reason
shown; message text; **Send** shown only after an eligible channel is selected; a single compatible channel comes
pre-selected); an existing open conversation turns the action into **Open conversation** instead of sending. The
dialog generates one `client_message_id` per opening, blocks double clicks, and keeps the typed text on error.

States follow the stored sync and request state: skeleton while loading, "Fetching contacts from WhatsApp…" during
sync, org empty, channel empty (never-synced and synced variants), a no-results state naming the search term with a
single clear control, offline state with retry, list load error with retry, sources error with retry, and the
disconnected banner/empty state with the last update date. When three or more loaded contacts have no saved name, the
screen hints that reconnecting the channel with the QR code brings back the names saved on the phone. The rules
behind the data are in [`contacts.md`](../concepts/contacts.md); the wire contract is in [`api.md`](api.md#contacts).
The mobile app provides the same grouped source sheet, origin presentation, `#` + A–Z rail, empty/error/syncing
states, details hierarchy and rich start-conversation sheet, gated on the instance `contacts.available` capability.

## Inbox, internal chat and Web Push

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
- When the organization has two or more distinct WhatsApp numbers, the list row subtitle and the details panel
 channel line add `via {phone}` (for example `WhatsApp · via +55 (21) 97390-0086`) from the organisation integration
 list (`integration_id` mapped to the formatted phone). With one number or fewer the indicator stays hidden.
- A conversation whose `agent_id` is `null` (a channel without an assistant) shows the localized "No assistant"
 label in the list, the header, the details panel and the control strip, without an assistant avatar. Handback is
 hidden for every writer role and a `409 conversation_without_assistant` response from the API shows the
 translated no-assistant error. Manual reopen and "Send and reopen" stay available, and the state returned by the
 server is applied as before.
- A member line (`agent_id` `null` with a non-empty `channel_owner_actor_id`) shows "{name}'s WhatsApp" (pt-BR
 "WhatsApp de {name}") instead of "No assistant" in the list, the header, the details panel and the control strip.
 The name comes from `usePeople(orgId)` for the actor id in `channel_owner_actor_id`, falling back to
 `personNameFallback(actorId)` when the person is not found or the people request fails. The details panel shows
 the member owner row with the member avatar and name; handback stays hidden because a member line has no
 assistant. The "via {phone}" indicator and the reassignment dialog stay unchanged.
- Loading, empty, filtered-empty and error are distinct states; `403` from visibility shows the denied state instead
 of an empty list. The conversation opens at `/orgs/:orgId/inbox/:conversationId`. A member-line conversation
 opened there replaces the URL with `/orgs/:orgId/inbox/internal/line/:conversationId` (push deep links, search
 snippets and bookmarks land in Internas).

### Conversation (`/orgs/:orgId/inbox/:conversationId`)

- The timeline brings the messages with `author_id`, `author_name`, `origin` and the signed URL of each attachment;
 the agent messages carry the `AGENTE IA` tag next to the configured agent name.
- A message with `origin` `device` (written on the connected phone) renders as an internal-user bubble named
  `conversation.authorDevice` (en-US "Via device"), never with the viewer's name; the account
  avatar still comes from the `account` avatar version. The inbox row preview shows the same label as the author
  when `last_message.origin` is `device`, and a device message never raises unread.
- When the conversation is `transferred`, unassigned, has an assistant and `last_message.origin` is `device`, the
  control strip shows the phone-paused state instead of the queue state: title `conversation.stripDeviceTitle`
  (en-US "Handled on the phone"), body `conversation.stripHumanBody` ("{agent} paused") and the human-mode
  badge, with the queue takeover action (`conversation.stripQueuedAction`) and the handback action
  (`conversation.stripHumanAction`). The state is derived
  from `last_message.origin` (`isDevicePaused` in `conversationData.ts`), so once the customer writes again the
  strip returns to the normal queue state. Handback is also offered in the row context menu and the header menu
  for any unassigned transferred conversation with an assistant.
- The control strip exposes takeover, handback, assign, close and reopen according to the conversation status and the
 actor level; each action is disabled while the request runs. The composer sends
 `POST …/conversations/{id}/messages` with a `client_message_id` generated for the attempt, so a retry is
 idempotent, and the selected attachments as `attachment_ids`.
- A `closed` conversation on an auto-reopen channel (`whatsapp`, `site`, `test`) keeps the composer enabled for an
 actor who can reply and take over, with the button "Send and reopen": sending reopens the conversation and assigns
 it to the sender (`reopened: true` in the response), and the screen announces "Conversation reopened and assigned
 to you". A `viewer` and a `closed` conversation on another channel keep the locked composer.
- `useOrgEvents` keeps the conversation current: `message.created` appends, `conversation.updated` and
 `assignment.changed` refresh the header and the controls, `read.updated` refreshes the unread counter. The hook
 reconnects with backoff and resumes from the last `seq` through `Last-Event-ID`.
- Opening the conversation marks it read with `POST …/read`; a `viewer` may do it too. The page keeps the read marker
 of the actor, not a global state.
- **Attachments, player and transcription.** Conversation media uses the per-file limit the server publishes in
 `ui-config` (`max_file_bytes`, default 104,857,600 bytes = 100 MB); the composer refuses a larger file when it
 is chosen, with the limit in the message, and the server enforces the same limit on the streamed bytes. This
 is separate from the 16 MB limits of the agent file library and the assistant test tab above. Audio renders
 with the built-in player (one at a time; the file is fetched with the session and played from a `blob:` URL)
 and, when the server transcribed it, the transcript below the player with a "Transcription" label; audio over
 2 minutes shows "Audio longer than 2 minutes: no transcription". Documents render as cards (download only,
 with a danger warning for executables and scripts); a file still downloading shows its pending state and a
 failed one shows the reason (expired, over the limit, download failed or not enough disk). `message.updated`
 refreshes the card in place without stopping playback or losing the scroll position.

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
- The Internas list also loads personal lines owned by the actor (`GET …/conversations?line=personal&line_owner=me&sort=recent&limit=200`)
 and merges them with the internal conversations by last activity. Personal rows reuse `InboxConvItem` with the
 contact avatar, the `internal.personalLineMeta` label ("WhatsApp de {name}", en-US "WhatsApp of {name}"), the
 device preview label, the unread from the row and a link to `/orgs/:orgId/inbox/internal/line/:conversationId`.
 The `internal.tabAll` and `internal.tabUnread` tabs include them, `internal.tabDirect` and
 `internal.tabGroups` do not, search matches the contact name
 and number, and the department filter does not apply to them. A personal conversation refresh is debounced
 like the Inbox list (200 ms) on `message.created`, `conversation.updated`, `read.updated` and `assignment.changed`
 for those conversations.
- `/orgs/:orgId/inbox/internal/line/:conversationId` renders `ConversationView` inside the Internas workspace, with
 the Internas list on the left and the details panel allowed; the mobile back link returns to `/inbox/internal`.
- A phone message (`origin` `device`) on a personal line keeps the row in the owner's Internas, assigned to the
 owner, shows the device preview and never offers handback because the line has no assistant.

### PWA, Web Push and notifications

- `console/public/manifest.webmanifest` and `console/public/sw.js` are served by the Harness with the Console; the
 app is installable and has no native build. The service worker has no fetch handler and does not cache the shell:
 `main.tsx` registers it at boot, and it only handles `push`, `notificationclick`, `pushsubscriptionchange` and
 `message`. On install it calls `skipWaiting()` and on activate it calls `clients.claim()`.
- **Notification core (`console/src/notifications/`).** Capability detection is pure and classifies the Console as
 `desktop-app` (the Tauri desktop `window.consoleHost` bridge is present), `insecure` (`isSecureContext` is false),
 `unsupported` (no `Notification`), `page-only` (no service worker, no `PushManager`, or the server has Web Push
 off) or `push` (all present). A browser hint (`brave` through `navigator.brave`, `safari`, `firefox` including Zen,
 `chromium`, `ios-browser` when iOS is not standalone, `unknown`) selects the guidance copy only.
- **Permission request.** `requestNotificationPermission` calls `Notification.requestPermission` synchronously as
 the first statement of the click handler, supporting both the Promise and the callback signatures, so Firefox,
 Zen and Safari see a user gesture. `observeNotificationPermission` listens to the `notifications` permission
 status when `navigator.permissions.query` is available and re-reads the permission on `visibilitychange`
 otherwise.
- **Registration lifecycle.** `registerForPush` reads `GET …/push/key` (with `enabled: false` push is off and the
 Console stays in `page-only`), waits for `navigator.serviceWorker.ready`, reuses an existing subscription only
 when its `applicationServerKey` matches the server key, and otherwise calls `unsubscribe()` and subscribes with
 the current key; it sends `{endpoint, keys: {p256dh, auth}}` to `POST …/push/subscriptions` and then confirms
 the real state with `POST …/push/subscriptions/lookup` (`{registered, id}`). Subscribe failures are classified as
 `push-service-unavailable` (an `AbortError` or push-service error, carrying the `brave` hint when Brave is
 detected), `denied`, `network` or `server-disabled`. Registration reconciles on Shell mount, organization switch,
 `visibilitychange` when the device preference is `on` and permission is `granted`, and when the service worker
 posts `subscription-changed`. The per-device preference lives in `localStorage` under
 `poph-console.notifications.<org>` (`on`/`off`); an unset preference is not auto-subscribed even when permission
 is already granted. Disabling for an organization writes `off` and calls `POST …/push/subscriptions/remove` for
 the current endpoint, which removes only this organization's row and never calls `unsubscribe()` on the
 browser-level subscription shared by other organizations.
- **Sign-out.** `Session.signOut` calls `POST …/push/subscriptions/remove` for the current organization and
 endpoint, best-effort with a 2 s budget, before clearing the token; the next actor who signs in on the device
 inherits no subscription row.
- **Permission prompt.** `NotificationPrompt` is rendered only on the Inbox route after the session is ready, and
 only when permission is `default` or `granted` with the device preference unset and not snoozed; it never shows
 on `insecure`, `unsupported` or denied states. On desktop it is a compact floating card anchored above the
 account area of the sidebar rail (at most 320 px wide, 12 px padding, 13 px text, 16 px bell icon, one-line title,
 one sentence, primary **Enable** and ghost **Not now**, 32 px buttons on pointer); on the mobile breakpoint it is
 a single-row inline strip at the top of the Inbox list (at most 56 px tall, 44 px touch targets). **Enable** calls
 `enable()` synchronously from the click, **Not now** snoozes the prompt for 14 days under
 `poph-console.notifications.prompt.<org>`, and `Esc` closes it and returns focus to the element that opened it.
- **Settings dialog.** The account menu of an organization (not the global menu) carries a **Notifications** entry
 labelled with the short state (`Active`, `Blocked`, `Insecure address`, `Off`, `Not supported`); selecting it
 opens the small `SofaModal` from `console/src/components/notifications/NotificationSettingsDialog.tsx`. The body
 shows a `SofaStatusDot` with the status label and one sentence; a **Notifications on this device** switch (or
 **Notifications in this app** in the desktop app) bound to the per-device preference; a **Sound** switch; a **Send test
 notification** button with result feedback; and a contextual guidance block. The device switch is disabled while
 the permission is denied or the state is `insecure` or `unsupported`. In `push` mode the test button calls
 `POST …/push/test` with the current endpoint and reports `ok`, `expired`, `rejected`, `unreachable` or
 `not_registered`; in `page-only` and `desktop-app` states it presents the notification locally.
- **Guidance per state.** The dialog explains how to allow notifications in each browser family (Chrome, Firefox,
 Brave, Safari), the Brave `brave://settings/privacy` **Use Google services for push messaging** setting, the
 Safari Sites notification settings, the secure-address requirement (`https` or `localhost`), the iOS Home Screen
 requirement, `page-only` (works while the Console is open), an administrator turning off server delivery, and the
 native desktop app behaviour.
- **Web Push payload and localization.** The server payload carries `version`, `kind` (`message.created`,
 `assignment.changed` or `test`), an English fallback `title`/`body`, `org_id`, `conversation_id`, `department`,
 `channel` and `url`; it never carries the customer name or the message text. The Console posts the localized
 `pwa.pushTitleMessage`, `pwa.pushBodyMessage`, `pwa.pushTitleAssigned` and `pwa.pushBodyAssigned` templates to
 the service worker as a `notification-templates` message on boot and on locale change; the worker accepts the
 message only from a same-origin window client, validates the keys and lengths (at most 200 characters each), and
 stores the record in Cache Storage `poph-console-notifications-v1`. On `push` the worker builds the title and body
 from the stored templates with `{department}` and `{channel}` substitution, falling back to the payload title and
 body, sets the tag and `renotify`, and uses the manifest icon. If a focused and visible same-origin Console window
 exists it shows then immediately closes the notification, except for `kind: "test"`, which always stays visible.
 On `notificationclick` it focuses an existing same-origin window and posts `{type: "notification-click", url}` so
 the page routes in-app, or calls `openWindow` with a same-origin URL when none exists. On
 `pushsubscriptionchange` it resubscribes with the old `applicationServerKey` when present and posts
 `{type: "subscription-changed"}` to the open clients.
- **Alert orchestration (`useConsoleNotifications`, mounted in the Shell).** Fresh organization events are
 prefiltered (`message.created` inbound on a customer channel or any internal message not authored by the actor;
 `assignment.changed` to the actor by someone else; events older than 60 s are ignored) and each candidate asks
 `GET …/notifications/events/{seq}` once through a queue that dedupes by `seq`, keeps at most four requests in
 flight and drops in-flight work on organization switch. When the decision is `notify: true`, the same rule drives
 both the chime and the OS notification. The 200 ms Web Audio chime plays while Sound is on and audio has been
 unlocked by the first user gesture, at most once per conversation per 10 seconds; the choice lives in `localStorage`
 under `poph-console.inbox-sound` (`on`/`off`) and defaults to on. The OS notification is presented only when the
 document is hidden or unfocused, the device preference for the organization is not `off`, and no active Web Push
 subscription covers this device (the desktop bridge always presents when hidden or unfocused). Presentation uses
 `window.consoleHost.notify` in the desktop app, `registration.showNotification` with a service worker, otherwise
 `new Notification`, with tag `conversation:<id>` and `silent` when the chime played; clicking routes to
 `/orgs/{org}/inbox/{conversation}` through the `notification-click` message or `consoleHost.onActivate`. The
 title and body are built in the Console locale from the `pwa.*` templates. A browser without `AudioContext` stays
 silent without throwing.
- **Desktop app notifications.** The Tauri desktop app does not use Web Push; the remote Console receives the narrow
 `window.consoleHost` bridge and sends notifications through the native platform backend, including when the
 window is minimized or unfocused. Details are in [`docs/guides/desktop-app.md`](../guides/desktop-app.md).
- The notification body is the department and the channel only; the title is "New message" or "New assignment". The
 customer name and the message text never enter the notification. Clicking it opens
 `/orgs/{org}/inbox/{conversation}`.
- The browser and platform matrix, the manual test steps and the expected result per browser are in
 [`docs/guides/notifications.md`](../guides/notifications.md).
- **Tab title count.** The document title carries a `(N) ` prefix where N is the number of unread conversations
 assigned to the current actor that are not closed; zero keeps the unchanged title. The shell refreshes the count
 from the same organization event feed (`message.created`, `read.updated`, `assignment.changed`,
 `conversation.updated`), on organization switch and when entering the Inbox, and clears it when the shell leaves.
- With `[matrix]` absent from the server configuration the Inbox and the PWA work exactly the same; the Channels
 screen is the only place that mentions the optional Matrix/Element integration, and it reads the org state with
 `connected: null` when the instance has no module.

## Directory extension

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

### Team screen

The Team screen (`/orgs/:org/users`; `/orgs/:org/empresa/users` also redirects to it) shows the people table
and mobile cards. Each person row has the Catalog pattern: a secondary small **Edit** button and a `···` menu
(`SofaMenu`, accessible name "Actions for {name}") with four items in order: **Edit roles and departments**,
**Channels**, **Connect WhatsApp** and **Remove** (danger, disabled with the removal reason appended to its
label when the person cannot be removed). Invitation rows keep one secondary small action. The person cell
shows a small `SofaCountChip` next to the name when the person owns one or more member-owned integrations
("1 channel", "{count} channels"): the screen loads `listOrgIntegrations(orgId)` once for the organization when
the session is allowed to see people, treats a failure as zero channels so the people list never breaks, and
refreshes the counts after the channels modal closes, reports a change or receives an `integration.updated`
event while open.

- **Channels** opens the core `MemberChannelsDialog`
  (`console/src/components/channels/MemberChannelsDialog.tsx`): a `SofaModal` (`size="md"`) titled
  "Channels of {name}" with the description "Conversations go to {name}'s Comigo, with no automatic reply."
  It calls `listOrgIntegrations(orgId, { owner: actorId })` (`owner_actor_id` filter) and lists only the
  WhatsApp-backed integrations owned by that person (other kinds are ignored). Each row shows the formatted
  phone ("number not registered" when empty), a `SofaStatusIndicator` (Connected success; Waiting for scan or
  Connecting attention; Disconnected danger; any other state raw) and the actions **Manage**, **Change
  device** and **Disconnect**. Loading shows a skeleton; a failure shows the error with retry; an empty list
  shows "No channels of {name} yet" and the primary **Connect WhatsApp** action, which closes the modal and
  opens `/orgs/:org/channels/whatsapp/connect` with `owner=user:<id>`, novo=1 and from=team (the wizard
  preselects the person from `owner=` and, with `from=team`, finishes and cancels back to Team).
- **Manage** opens the same `WhatsappDrawer` as Channels (non-advanced) for that integration, with the
  organization's agents and departments from the home data; saving refreshes the list and invalidates the
  home cache, and **Disconnect** inside the drawer closes it and opens the confirmation.
- **Change device** closes the modal and opens `/orgs/:org/channels/whatsapp/connect` with
  `integration=<id>`, passo=2, trocar=1 and from=team.
- **Disconnect** opens the existing `DisconnectDialog` for the row (the member bullet names the person);
  confirming calls `POST /admin/v1/orgs/{org}/integrations/{id}/whatsapp/disconnect` with `If-Match` of
  the row version, keeps failures in the dialog, and on success refreshes the list, invalidates the home
  cache and reports the change to the Team count.
- **Live refresh:** while open, the modal subscribes to the organization event stream
  (`useOrgEvents(orgId, { loadUnread: false, ... })`) and reloads the owner-filtered list on
  `integration.updated`, also reporting the change to the Team count.
- **Connect WhatsApp** in the person menu navigates directly to
  `/orgs/:org/channels/whatsapp/connect` with `owner=user:<id>`, novo=1 and from=team.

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

## Generic module host

The generic module host under `console/src/extensions/modules/` mounts an externally built
module bundle with `mount(element, host)`. The host carries the organization id, locale, theme,
the below-route path and search string, `navigate`, a prefix-bound `request` and `openCase`,
and it never exposes the session bearer to the module. The contract stays at ABI 1.

**Assistant channel.** A host may carry the optional `assistant` member:
`assistant.ask(prompt, options?)` sends one text question to the Console assistant and settles
with a typed result — `{ status: "ok", text }` for a reply, or
`{ status: "unavailable", reason }` when no reply is available. `ask` never rejects and never
waits without a bound: a missing assistant port, an empty question, an aborted signal, an
expired timeout and an assistant failure all settle as `unavailable` with a machine-readable
`reason` (`assistant_unavailable`, `invalid_prompt`, `invalid_timeout`, `aborted`, `timeout`,
`assistant_error`). Callers pass `options.signal` to cancel and `options.timeoutMs` to bound
the wait; the default bound is 120 seconds. A module detects support by checking
`host.assistant` and disables the related ability when the member is absent. The Console shell
supplies the concrete assistant port, backed by the same assistant API the panel uses: each
question opens a short-lived thread in the shell organization, streams one turn, answers any
interface request as unavailable because the port is text-only, and removes the thread when the
turn settles. The module host wiring only forwards it, and the member
stays absent until a port is supplied.

## POP Flow extension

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
one request callback, the optional focus mode and, when the shell supplies a port, the assistant
member described above. Navigation stays on the Harness organization route
`/orgs/:orgId/flows` and `/orgs/:orgId/flows/:draftId?…`, while every module request uses the tenant. The
editor query carries the legacy `panel` and `block` names beside the spec names `view`, `node`, `problems`,
`test`, `describe` and `generated`. The host parses both shapes into the matching route fields and hands them
to the module unchanged; the module applies the surface precedence (`describe`, then `generated`, then
`problems`, then `test`, then the legacy panel, then a bare node) and keeps the node selection beside any
surface. On navigate the host writes the spec names together with the legacy companions: an absent `panel`
is derived from the winning spec surface (`generated` to `publish`, `problems`, `test`, a bare node to
`block`; `describe` has no legacy panel) and an absent `block` is derived from `node`, so an older module
build keeps working through `panel` and `block` alone. The ABI stays 1 in both directions. The callback prefixes `/v1/pop-flow`, injects the Flow credential, refuses absolute URLs, other tenants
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
claims it, or a module disabled or unavailable, changes no layout..

## Design decisions

Decisions that shape how the screens behave, consolidated from the screens above.

- **Transfer reasons in `jev_json.handoff_situations`**, not in `scope.handoff.reasons` of the instructions (see [Deviations from the UX_SPEC](../contributing/console-development.md#deviations-from-the-ux_spec)).

- Limit of 15 reasons and 300 characters applied **on the screen**; the API accepts more (measured: 16 reasons and one
 of 301 characters were written).

- Default department and human department **do not go back to "none"** after being defined: the API treats `null` as
 "do not touch" (measured: "nothing to change") and accepts `""` only as an error.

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

- **Form by schema as a tested component**, outside the screen.

- **The WhatsApp number is optional and validated on the screen**; the server passes the number to Evolution without
 validating the format, so the lock is the screen's.

- Enter sends and Shift+Enter breaks the line: it is the default of a chat, and the Send button remains accessible
 through Tab.

- Changing conversation in the middle of the turn **cancels** the turn of the previous conversation. The alternative
 (leaving it running in the background) would leave the operator with no way to cancel and would show events of one
 conversation on another screen. Since the server cancels through the connection drop, nothing stays pending.

- A transferred conversation blocks the sending on the screen (as UX_SPEC §3.6 requires). The server, which already
 refuses an AI answer in that situation, is not changed.

- The list loads the first page of 50 conversations; the others enter with "Load more".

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

- A turn recorded by older versions (it has `tools` and does not have `tool_calls`) shows only the names, with the note that
 state, reason, duration, arguments and result were not recorded. A turn without a call and without `tools` shows
 "No tool was called in this turn".

- Refused uses the attention tone, the label "Refused, did not run" and the orange side mark: it does not depend on the
 colour alone. Executed uses the success tone.

## Message replies in the Console

A replying bubble shows a quote block between the header and the content; the block never nests.
The block is built from the `reply` object of the message (contract in [`api.md`](api.md)) by the
shared module in `console/src/replies/` (`replySummary`, `replyTarget`), also imported by the app.

**The block.** A 3 px author bar and the author name in 12/16 semibold use the quoted author's
color: contact and group participant `--poph-reply-contact-ink`, assistant `--pop-info-strong`,
team member `--pop-identity-members`, sent from the phone `--pop-success-text-card`, unknown
`--pop-text-muted-card`. The name is "You" when a member quote's `author.id` matches the session
member, "You (from the phone)" for a phone-sent quote on the owner's personal line and "Via device"
otherwise, the assistant name for `agent`, and the received name (or the reaction-style participant
numbering when a number is present) for participants. The body is plain text only: markup becomes
text and line breaks become spaces; a transcript never appears in the block. Text quotes show up to
3 lines; media quotes show an icon with the caption or the kind label ("Photo", "Video", "GIF",
"Sticker", "Audio", "Document", the voice badge) in up to 2 lines, plus the duration for video,
voice and audio, and the file name (one line, ellipsized) for documents without caption. Location,
contact and poll show their own label; any other unrecognized kind shows "Unsupported message". A
protected (password or dangerous) quote shows the lock icon and never a thumbnail. A summary with
no text, file name, duration or thumbnail, of kind `text` — or of kind `other` by an unknown author
with no name and no id — renders only "Original message unavailable", italic, with no name. A
thumbnail, when the page budget included one, sits at the right edge at 48 px wide; a sticker
thumbnail renders whole at 36 px; media still downloading, failed or dangerous shows icon and label
only.

**Choosing a message to quote.** Three entry points, all gated by `can_reply` on the message (a
server that omits `can_reply` hides the action, and `false` hides it too): the hover or keyboard-focus
actions beside the bubble, whose menu carries Reply, React and Copy text; a double-click on the row
space outside the bubble (inside the bubble it keeps its meaning: text selection, links and media);
and `Alt+R`, which quotes the message holding focus or, from the composer, the latest received
quoteable message. Internal chats reuse the same bubbles and composer with Reply and Copy text and no
reactions control; their `Alt+R` falls back to the latest message from someone else. A read-only
caller sees blocks and jumps but no Reply entry anywhere.

**Banner, draft and sending.** Choosing a message opens a banner inside the composer frame, above
the queued attachments (2 text lines, a 32 px cancel button), moves focus to the text field and
announces "Replying to {name}". The composer hint reads "Esc cancels the reply". `Esc` first closes
an open menu, emoji list or dialog and only then cancels the quote; cancelling never deletes the
typed text. The draft — text plus quote — is kept per conversation (`internal:{id}` key for internal
chats), survives switching conversations, and the quote clears only when the send is accepted; a
failed send or file retry keeps the same quote. If the send answers `reply_target_not_found`, the
banner closes, the text stays and the Console shows "The message you were replying to no longer
exists." With several files only the first upload carries `reply_to_message_id`. A delivered bubble
whose quote never reached the channel (`delivery: skipped`) shows "Sent without the quote on
WhatsApp" under the content.

**Jumping to the original.** Activating the block (the block is a button whose label is "In reply
to {name}: {summary}. Go to the original message") scrolls the original to the center, focuses it
and highlights its whole row for 1.6 s; under reduced motion the movement is instant and the
highlight has no animation. In the other states there is no jump, and a status notice shows for
2.6 s: "The original message is no longer in this conversation." (`missing`), "This message is from
an earlier conversation." (`other_conversation`) or "This message is from another WhatsApp chat."
(`other_chat`). An original that arrives late links through `message.updated` and the block starts
jumping without a reload, at the same height when the summary text is unchanged. Screen readers
read author, quote and content in that order.

**Strings** (`conversation.reply.*`, en-US): Reply ("More message actions" labels the menu button),
Copy text, Replying to {name}, Cancel reply, In reply to {name}: {summary}. Go to the original
message, You, You (from the phone), Via device, GIF, Location, Contact, Poll, Unsupported message,
Original message unavailable, the three state notices above, Sent without the quote on WhatsApp, The
message you were replying to no longer exists. and Esc cancels the reply. Kind labels reuse the media
catalogue (Photo, Video, Sticker, Audio, Document and the voice badge).

## Limitations

Known limits of the Console today, consolidated from the screens above.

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

- **No automated browser test in the CI** (low, already recorded): the screen proof was manual (browser check),
 and the CI runs the component tests.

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
 long; the files and routing list also does not paginate above 200.

- **List without pagination above 200** (medium): it asks for `limit=200` and ignores the cursor, like the others.

- **Deletion without undo** (medium, by design): the lock is typing the type; what is deleted does not come back.

- **Type not normalised** (low): `whatsapp`, `WhatsApp` and `whatsapp ` are different types for the server; the screen
 removes leading and trailing spaces, but does not change the case.

- **Connection state may become old** (low): the screen updates on loading and when the operator asks; outside the
 `awaiting_scan` loop, there is no automatic query.

- **No browser capture in the CI** (low): the screen proof was a local Playwright script, outside the
 CI; the CI runs the component tests.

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

- **Low, after 412:** the fields the other person changed keep showing the old value until the page is reloaded. The
 next save does not undo them.

- **Low:** `farewell`, `response_safe`, `g7_action` and `g7_response` only appear as defined or not defined. Editing
 requires a short task.

- **Medium, image preview:** it uses `data:` because the content policy of the Console allows `img-src 'self' data:` and
 not `blob:`. Using `blob:` requires changing that policy in the server (`crates/poph-server/src/console.rs`), outside
 this front.

- **Medium, PDF and Office:** they only download; there is no viewing inside the screen.

- **Low, large file:** the download loads the whole file into memory (up to 16 MB), without resumption.

- **Low, 404 of the proof:** the 404 of the browser was intercepted in the test (the file was not removed from the
 disk). The 404 of a file removed from the disk was proven by HTTP.

- **Low, browser warnings:** when a response gives 404, the browser writes a generic warning in the console ("Failed to
 load resource"). It does not bring the content of the file.

- **Medium, long conversation:** the history returns at most 50 turns. A turn outside that window does not appear, and
 neither do its files.

- **Low, failure reason:** "failed to send" does not bring the technical reason, because the queue item does not
 record that cause.

- **Medium, real transfer:** the transfer was not triggered on the test server (it depends on the G1 deciding, and the
 fake provider does not produce that). Transferred and reopen were proven with a simulated answer in the component
 tests and, on the real server, only the reopen (HTTP, `If-Match`).

- **Medium, streaming through the screen:** the visual path of the streaming and of the cancellation was proven with a
 simulated stream in the component tests; in the browser, only up to the creation of the conversation.

- **Low, list:** without a preview of the last message and without search; first page of 50.

- **Low, file field:** the native browser selector shows the text in English or Portuguese according to the system
 language ("Choose files", "No file chosen").

- **Low, cancellation message:** the screen says that the answer was not generated; the server does not say the reason
 to the customer (it is the connection drop), so the notice does not include the technical reason.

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

- **Low, limit of 50 turns** in the read.

- **Low, modal:** the conversation stays inert while the panel is open.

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

- **Medium, preview width:** the `lg` modal has 760 px. In a 1280 px window the image stays at ~718 px of width, and the
 80% limit only weighs in narrower windows. If a bigger image is wanted, the `xl` size of SofaUI solves it (it exists
 in the component; its width was not measured).

- **Medium, top bar up to 1320 px:** the trail shows only the agent and the tab. Organisation and "Agentes" disappear in
 that range, because the whole trail would cut the names; the full context comes back above 1320 px. If the whole trail
 at 1280 px is preferred, with cut names, it is only a matter of changing that limit.

- **Low, PDF and Office:** they remain download only, as before.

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

- **Low, proof with the model:** the proof server did not have the embedding model, so the "Search ready"
 state was proven only by the component test, not on a real server.

- **Low, clicks:** all of them were by automation, not by a person.

- **Deletion of a product in a cart is refused without `force`**: the API refuses with
 `409` when there are cart items and only deletes with `?force=true`; the screen sends `force` after the extra
 confirmation. Measured by HTTP: `409` with `cart_items: 2` and `carts: 1`, `GET` afterwards with `200`;
 with `force=true`, `200` and `GET` with `404`. A product without a cart leaves without `force`, as before. The CLI keeps
 requiring `--force` always (conscious divergence, recorded).

- **A text of its own for the price is not distinguished from the calculated one on the read** (medium, contract): the
 API returns only the text in force; the screen treats the price change as "go back to calculating" so as not to leave
 the old value. A text of its own that the operator wants to keep has to be typed again after the change.

- **Automatic price with a thousands separator**: the server formats `R$ 8.900,00` and `R$ 2.450,00`.
 Only the text typed by the operator comes out as it was typed.

- **A cart that cites the deleted product** (low): the cart item loses the reference to the product and keeps the stored
 price (measured in the test database: empty `product_id`, price `45000` kept). The screen does not read a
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
 means changing the category linked to the agent, which is the task of the agent tab and of the CLI.

- **Departments and categories: list without pagination** (medium, above 200 records): the screen asks for `limit=200`
 and ignores the cursor, as in the organisation list. The agent count also reads only the first 200.

- **Product listing refuses `limit`** (medium, server defect): `GET /products` with `limit`
 answers `400 invalid_request` (the reading of `limit` together with `all` in the `QueryProducts` of
 `crates/poph-server/src/api/products.rs` fails). The screen works around it by paginating only with `cursor`. The API
 consumer and the CLI were not checked against that; the right thing is to fix the route and cover it with a test.

- **Category deletion does not update the agent version** (low): whoever loses the category keeps the same version; an
 agent form opened before does not receive `412`. Same effect as the department, measured in round 2 (`version` 2 before
 and after).

- **The deletion count reads one agent at a time** (low): the screen reads the detail of each agent of the org to know
 whether it uses the category. With many agents, the dialogue takes longer to open.

- **An org token does not edit its own organisation through the screen**, although the API allows it (`docs/reference/api.md`:
 PATCH "global; org on its own"; measured: the change passes with an org token). That is why the organisations section saying the server answers 403 in that case is wrong.

- **Department deletion does not update the agent version** (low): the agent that loses the department keeps the same
 version; an agent form opened before does not receive 412.

- **Missing favicon** (low): the server does not serve `/favicon.ico`; the browser records 404 in the console. It does
 not affect the screen.

- **Copy:** every interface string comes from the i18n catalogue (`console/src/i18n/`); a new screen adds its keys to both locales.

- **Partial operation**: the health screen, the plugin list and exporting/importing the
 organisation exist; cluster, migration and installing or removing a plugin remain outside. What is missing is in the
 sections "Instance health" and "Exporting and importing the organisation".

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
 migrating the router was out of scope.

- **The preview does not follow the draft** (medium, when editing): it shows the saved text until the next save; the
 caption under the preview says that. Seeing the markdown of what is on the screen would require a composition route without
 writing, which does not exist.

- **The preview was never edited by hand** (low): the screen sends only `structured`. The contract accepts pure
 `markdown` (`derived_from_json = false`), but that shape has no editor in the Console — whoever needs it uses the CLI
 (`--markdown-file`). When saving through the screen, a manual markdown is replaced by the composed one.

- **Agent list without pagination** (medium, above 200 agents): `limit=200`, without a cursor.

- **No agent CRUD** (medium, by scope): creating, editing and deleting an agent remains in the CLI/API; the list only selects.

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

- **First-run reindex is a hint:** when `POST /admin/v1/orgs/example` returns `index.notice` (the embedding model is
 unavailable), the test tab shows the warning and the commands (`poph kb reindex` and `poph product reindex`);
 there is no reindex button yet.

- **First-run needs managed mode:** the browser model setup calls `/admin/v1/instance/model`, which answers
 `409 managed_mode_required` without `poph serve --managed`; the Console then hides the setup and the model is
 configured through the environment or `poph.toml`.

- **Suggested questions last for the tab session:** they come from the example creation response; reloading the
 same tab keeps them in `sessionStorage`, and a new tab or clearing the storage shows the test chat without them.

- **First-run choices and external identities:** the Console decides global scope by the session rule above; a
 platform external token that sees a single organization is treated as org scope and does not receive the model
 setup screen even though the server would authorize the route.
