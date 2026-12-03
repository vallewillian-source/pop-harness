# UX/UI specification — POP Harness Admin Web Console (Rust)

> **English copy.** Text the product prints (UI labels, CLI output, log lines, error messages and prompts) is
> shown here in English translation; identifiers, commands, routes, configuration keys, metrics and test names
> are kept literally as published. The classes of retained Portuguese are listed in `AUDIT_REPORT.md`.

> **Document:** `console/UX_SPEC.md`  
> **Task:** HR-37  
> **Requirements base:** Overview `docs/OVERVIEW.md` (the former PRD §10 and §13 is in `docs/JEV.md` and `docs/CONSOLE.md`), Decisions `DECISIONS.md` (D-03 to D-10) and Console `docs/CONSOLE.md`  
> **Date:** 19/11/2026

---

## 1. Visual identity, tokens and technical foundations

The POP Harness Web Console is a tool for **strictly internal** use (administration, support and engineering at
SofaCoding). The primary design goal is **high information density, prolonged operational ergonomics and the
absence of aesthetic noise**. It is not a commercial landing page: the interface favours scannability, strict
tabular alignment, proportional typography with monospace where it belongs, and immediate clarity about the
operational state of the engine.

### 1.1 Formal decision on tokens and background colours

| Role | SofaUI token | Hex value | Use in the Console |
|---|---|---|---|
| **Dark Default Background** | `--pop-bg` / `primary` / `surface` | **`#151719`** | **Official and canonical background.** The legacy instruction that cited `#121a24` is **formally revoked and rejected** in this specification, consolidating absolute parity with `DESIGN.md` and the SofaUI components. |
| **Light Background (Light Peer)** | `--pop-bg-light` | **`#F5F6F7`** | Activated through the `data-theme="light"` attribute on the `<html>` root element or the class `cpd-theme-light` on `<body>`. |
| **Raised Surface (Cards/Sidebar)** | `--pop-surface-raised` | **`#1C1F22`** | Sidebar, Topbar, section headers, form panels and dialogue boxes. |
| **Recessed Surface / Frosted Glass** | `--pop-surface-glass` | **`#212529`** | Background of inputs, table headers (`<thead>`), code blocks and secondary cards. |
| **Hover / Interactive Surface** | `--pop-surface-hover` | **`#2A2F34`** | Selected table rows, active menu items and secondary buttons on hover. |
| **Subtle Divider Line** | `--pop-line` | **`#2C3236`** | Card borders, horizontal dividers and form field outlines. |
| **Emphasis / Focus Line** | `--pop-line-strong` | **`#494F57`** | Borders of drag & drop upload zones and focus outlines of elements. |
| **Primary Text (Titles and Data)** | `--pop-text-primary` | **`#EEF1F4`** | Main texts, field labels and important numeric values. Contrast 13.8:1 on `#151719`. |
| **Secondary Text (Descriptions)** | `--pop-text-secondary` | **`#C0C7CE`** | Supporting paragraphs, auxiliary form texts and table values. Contrast 8.9:1. |
| **Muted Text (Metadata)** | `--pop-text-muted` | **`#8D959E`** | Slugs, SHA-256 hashes, timestamps, keyboard shortcuts and placeholders. Contrast 5.2:1 (meets WCAG AA). |
| **Primary Action / Accent** | `--pop-accent` | **`#F5A623`** | Primary action buttons (CTA), active tabs, streaming cursors and dirty status indicators. |
| **Accent Soft** | `--pop-accent-soft` | **`#372C1A`** | Background of accent badges, warning alerts and banners of transferred conversations. |
| **Accent Text** | `--pop-accent-text` | **`#16120A`** | Dark high-contrast text on the amber button `--pop-accent`. |
| **Success / Healthy Operation** | `--pop-success` | **`#68D39A`** | Badges of active agents, online instances, approved RAG scores and 200 OK. |
| **Danger / Destructive Action / Error** | `--pop-danger` / `danger-fill` | **`#F28B8B`** / **`#C24A4A`** | Error badges, irreversible delete buttons, HTTP 5xx and turn cancellation. |
| **Informative / Processing** | `--pop-blue` | **`#3B82F6`** | Test customer message balloons, streaming indicators and waterfall charts. |

### 1.2 Mandatory consequences of consuming SofaUI (HR-05 / D-03)

The integration test of the `@sofacoding/sofa-ui` library carried out in HR-05 established three inviolable
structural requirements for the Console in Vite/React (HR-38):

1. **Static font routing:** SofaUI uses absolute paths `/res/fonts/...` in its compiled CSS. The Web Console
   (through `rust-embed` and the axum server) **must serve the WOFF2 files of `IBM Plex Sans` and `IBM Plex
   Mono` on the route `/res/fonts/`**. In the Vite development build, the folder `apps/frontend/res` must be
   mapped through an alias or a public link at `apps/pop-harness/console/public/res`.
2. **Canonical styling of `<body>`:** SofaUI is a purely presentational library that does not style the host
   root element. The Console must explicitly declare in its entry file (`src/main.css` or `index.html`):
   ```css
   html, body {
     margin: 0;
     padding: 0;
     background-color: var(--pop-bg, #151719);
     color: var(--pop-text-primary, #EEF1F4);
     font-family: var(--pop-font-sans, "IBM Plex Sans", -apple-system, BlinkMacSystemFont, sans-serif);
     -webkit-font-smoothing: antialiased;
     -moz-osx-font-smoothing: grayscale;
   }
   code, pre, .font-mono {
     font-family: var(--pop-font-mono, "IBM Plex Mono", monospace);
   }
   ```
3. **React singleton:** The library consumes the React and ReactDOM provided by the host app (peer dependency).
   The Vite bundler must guarantee a single instance at runtime (`resolve.dedupe: ["react", "react-dom"]`).

---

## 2. Information architecture and navigation map

The Console is served as a Single Page Application (SPA) embedded in the `poph` binary, reached at the root `/`.
Access requires an administrative Bearer Token validated by axum.

### 2.1 Hierarchy of routes and screens

```text
/login                                         --> Admin Login Screen (Token)
│
├── /orgs                                      --> Organisation List (Multi-tenant)
│   ├── /orgs/new                              --> Org Creation Modal
│   │
│   └── /orgs/:org_id                          --> Panel of the Selected Organisation
│       ├── /structure                         --> Product Categories & Departments
│       ├── /agents                            --> Catalogue of Service Agents
│       │   ├── /agents/new                    --> New Agent Modal (Create)
│       │   │
│       │   └── /agents/:agent_id              --> Agent Details (7 Tabs)
│       │       ├── #instructions              --> Tab 1: Instructions (Form + Preview)
│       │       ├── #knowledge-base            --> Tab 2: Knowledge Base & RAG
│       │       ├── #products                  --> Tab 3: Products & Official Prices
│       │       ├── #files                     --> Tab 4: File Library (16 MB)
│       │       ├── #routing                   --> Tab 5: Routing & Human Handoff
│       │       ├── #integrations              --> Tab 6: WhatsApp & External Plugins
│       │       └── #model-jev                 --> Tab 7: LLM Parameters & Jev Gates
│       │
│       └── /agents/:agent_id/test-chat        --> Full Test Chat
│           └── ?turn=:turn_id (Drawer)        --> Side Panel of the "Why" per Turn
│
└── /operation                                 --> Operational Panel of the Instance
    ├── #health                                --> Health Metrics (RAM, Queues, Latencies)
    ├── #cluster                               --> Static Cluster Topology (cluster.toml)
    ├── #plugins                               --> Plugin Process Supervisor
    └── #migration                             --> POP Atende Importer & Org Backup
```

### 2.2 Structure of the global shell (App Shell)

The layout is divided into three fixed zones:
1. **Collapsible sidebar (240 px; 64 px in focus mode):**
   - **Top of the rail (CF-06, round 1):** the top depends on the screen, as in the drawing — never both.
     - **In the list (`/orgs`, board 01): the cluster identity chip.** A 32 px high box, `--pop-surface-glass`
       background, 1 px border, 14 px server glyph in `--pop-text-muted` (the same drawing as FigCraft; SofaUI
       does not have that glyph), the name "POP Harness Cluster" in 12.5 px Medium and the status dot on the
       right. The dot is green when the instance answers, red when `/healthz` answers degraded (503) or does not
       answer, and neutral while health has not arrived; the situation also goes in the `title` and in a
       screen-reader-only text ("POP Harness Cluster · instance answering" — "instance answering"). In focus
       mode it becomes a 32×32 tile with the name in the `title`; below 900 px as well.
     - **With an organisation open (`/orgs/:orgId/...`, boards 02 and 05): the organisation selector
       (combobox).** A 32 px box with `--pop-surface-glass` background, 1 px border, amber building icon, the
       name of the open organisation and the up and down arrows. The text changes with the URL: "Select organisation" outside an organisation and "No organisation" when there is none.
     - When it opens, the popover (in the `body`, fixed, next to the rail in focus mode) puts the focus on the
       field "Filter organisations…", which filters by name or slug ignoring accents
       and case. The list brings "All organisations" ("All organisations", only with a global token and
       without a filter) and the organisations the token can see, each with name, slug, status dot (active in
       green, inactive in grey) and a check on the current one.
     - Keyboard: down arrow opens the popover or moves the option; arrows, Home and End walk the list; Enter
       chooses; Esc closes and returns the focus to the trigger. Clicking outside closes without returning the
       focus. Choosing goes through the unsaved-changes guard (the same path as clicking the row in the list);
       choosing the organisation that is already open only closes.
     - Accessibility: the trigger is `role="combobox"` with `aria-haspopup="listbox"`, `aria-expanded` and
       `aria-controls`; the list is `role="listbox"` and the field uses `aria-activedescendant`. It does not use
       the form `SofaSelect`, because SofaUI has no navigation combobox with a popover.
     - Org token: the trigger shows the organisation itself, stays disabled and does not open the list.
     - Focus mode: the trigger becomes a 32×32 tile with the icon only, with `title` and `aria-label` carrying
       the organisation name. Below 900 px the trigger also becomes the tile.
     - **In the agent view (`/orgs/:orgId/agents/:agentId/...`, board 03, CF-07): the back link and the agent
       combobox**, in place of the organisation selector.
       - **Back link:** "← Agentes da Org" ("Org Agents") at 22 px height, 12 px arrow and 11 px text in
         `--pop-text-muted`, with a 4 px inset. It goes to `/orgs/:orgId/agents` and goes through the
         unsaved-changes guard like any internal link. In focus mode only the arrow stays, with `aria-label` and
         `title` "Agentes da Org".
       - **Agent combobox:** a 36 px box (measurement from the drawing), `--pop-surface-glass` background, 1 px
         border that turns amber with the popover open, 14 px bot icon in amber, agent name in 12.5 px Medium
         and a 10.5 px subtitle in a muted tone with the **real model and situation** ("gemini-3.8-flash ·
         Ativo"; without a model of its own, "server default model · Active" — "server default model"). The
         up/down arrows stay on the right.
       - When it opens, the popover (in the `body`, fixed, next to the rail in focus mode) puts the focus on the
         field "Filtrar agentes…" ("Filter agents…"), which filters by name or slug ignoring accents and case.
         The list brings the organisation's agents with name and the same model-and-situation subtitle, and a
         check on the open agent.
       - States: "Carregando agentes…" ("Loading agents…"), "No agent in this organisation" ("No agent in
         this organisation"), "Nenhum agente encontrado para “termo”" ("No agent found for “term”") and, on
         failure, "Could not read the agents: reason" — the rest of
         the menu keeps working. Every read ends in ready or error, including through the 12 s deadline.
       - Choosing navigates to `/orgs/:orgId/agents/:novoId/instructions` through the unsaved-changes guard; the
         agent that is already open only closes the popover. Keyboard and focus: the same as the organisation
         selector (arrow opens, arrows/Home/End walk, Enter chooses, Esc closes and returns the focus to the
         trigger).
       - Data: **one** query per organisation (`GET …/agents`), kept while the rail lives; an agent that is not
         in that list is read on its own (`GET …/agents/{id}`) and, if it no longer exists, the trigger shows
         "Agent not found".
     - The instance version continues in the footer (the drawing also shows it in the header chip).
   - **Grouped navigation:** the three groups of `navigation.ts` — *TENANTS E RECURSOS* ("tenants and
     resources"), *RUNTIME E MOTOR* ("runtime and engine") and *SISTEMA* ("system"). The active item uses the
     SofaUI tonal step (raised background, no coloured side border); the counter on the right is a thin-bordered
     chip.
   - **Agent cockpit (CF-09, board 03):** on the routes `/orgs/:orgId/agents/:agentId/...` the menu stops being
     the organisation navigation and becomes the agent's vertical cockpit, in the order of the drawing:
     - first block, **without a section title**: *Instructions & Prompts*, *Knowledge Base*, *Agent Files*,
       *Routing & Skills*, *Model & Parameters (Jev)*;
     - section **Diagnostics & Test** (phrase box, 10.5 px Medium, without the upper case and the letter
       spacing of the other sections — that is what board 03 draws): *Test Chat* and *Turn Inspection*;
     - each active item points at the real agent tab in `App.tsx` (`instructions`, `knowledge-base`, `files`,
       `routing`, `model-jev`, `test-chat`) and goes through the unsaved-changes guard. *Turn inspection*
       has no screen yet: it stays `emBreve` ("coming soon"), disabled and without
       navigating — no invented page;
     - the cockpit items have a 12.5 px label (the rest of the rail stays at 12 px), as in the drawing. The
       glyphs come from SofaUI: `IconFile` (document), `IconDatabase` (book), `IconFolder` (files),
       `IconWorkflow` (flow), `IconSliders` (cpu/parameters), `IconMessage` (chat) and `IconList` (terminal);
     - *Integrations* (`/integrations`) does not appear in the drawing and remains reachable through the tabs
       inside the agent screens, which this menu does not replace;
     - outside the agent routes the rail does not change: the groups and items of `navigation.ts` stay the same
       (they also feed the global search of the header).
   - **Footer:** instance version on the left, the `?` shortcuts button and, on the right, the button that
     collapses the menu. In the agent view (CF-09) the version gives way to **"Agente: <nome>"** ("Agent:
     <name>"), as in board 03 — the name comes from the same read as the agent combobox, with no new query, and
     is cut with an ellipsis when it is long. The `?` button stays (it is the only visible path to the
     shortcuts); the version remains visible in the header chip.
   - **Focus mode (board 04 of the drawing):** a 64 px rail with 34×34 px icons, the expand button at the top,
     the cluster chip (in the list) or the organisation selector (with an organisation open) reduced to the
     32×32 tile and the shortcuts in the footer. In the agent view, the back link becomes the arrow and the
     combobox becomes a 32×32 tile with the bot icon (CF-07). The label of each item stays in the DOM (hidden by
     clipping, for screen readers) and comes back as a `title` on hover — including in the "coming soon" items
     of the cockpit, which in expanded mode have no `title`. In focus mode the section title "Diagnostics & Test" and the "Agente: <nome>" of the footer are gone, as in board 04 (which has no text in the collapsed
     rail). The keyboard focus follows the state change.
2. **Global topbar (56 px high):**
   - A 1 px bottom border in amber (`--pop-accent`, `#F5A623`) across the whole screen; `--pop-surface-raised`
     background.
   - Three columns: on the left, the `P` monogram, the brand name, the instance version chip (`v0.1.0`, from
     `/healthz`) and the navigation trail (clickable breadcrumbs, e.g. `Organisations / Example / Structure`; in
     the agent view, three steps: `Example / Dr. Beatriz / Instructions`); in the centre, the global search; on
     the right, state, token scope (outside the agent view), sign-out and help.
   - **Column widths (CF-08, measured at 1440 px):** the left and right ones have the width of their own content
     and the search gets up to 420 px between them, at least 220 px (`clamp(220px, 35vw, 420px)`); the remaining
     space is split equally on both sides of the search (`justify-content: space-between`), as in the drawing
     ("hug" at the ends, search "fill" with a ceiling). At 1440 px the search measures 420 px, at 1280 px 420 px
     and at 1100 px 385 px. Whatever does not fit is cut inside its own column, never over the search.
   - **Navigation trail (CF-08, CF-11):** each crumb is a step with the separator inside it. The crumb of the
     current screen (the last one) **never shrinks**: it appears whole, with `aria-current="page"` and no
     `title`. The previous ones shrink by priority — the farther from the current one, the earlier they cut with
     an ellipsis (`flex-shrink` = distance to the current one) — and each one carries the full text in the
     `title`. On an agent route the trail has **three steps** (organisation › agent › tab, without
     "Organisations" or "Agentes"): the organisation is a link to `/orgs/:id`, the agent is a link to the agent
     root when there is a tab (at the root itself it is the current crumb, without a link) and the tab is the
     current screen. With three steps it fits whole at 1440 px and at 1366 px (measured: 280 px of trail at
     1440, against ~450 px with the five crumbs before CF-10); on the organisation screens nothing changed.
   - **Global search** (in the centre, up to 420 px): a single field for organisations, screens and `poph`
     commands, with the shortcut `⌘K` (or `Ctrl K`) visible inside the field. The result comes out in groups, in
     this order: *Organisations* (name or slug, as before), *Screens*: the sidebar entries that exist for
     the current URL — an organisation or an agent only appears when they are open) and *Comandos do poph*
     (only the commands checked in the binary). Arrows walk all the groups; Enter opens the organisation or the
     screen through the unsaved-changes guard, or copies the command to the clipboard with a short notice; Esc
     clears and closes. With nothing found: "Nada encontrado para “termo”" ("Nothing found for “term”").
   - **Header of the agent view (CF-10, board 03):** only on the routes
     `/orgs/:orgId/agents/:agentId/...` the header comes closer to the drawing, in three points. (a) The search
     starts asking "Search instructions, parameters or turns of this agent…" ("Search instructions, parameters or
     turns of this agent…") and the *Telas* list swaps the agent entries of the organisation menu for the six
     cockpit tabs (Instructions & Prompts, Knowledge Base, Agent Files, Routing & Skills,
     Model & Parameters (Jev) and Test Chat), each opening the real route; organisation, structure,
     products, agents, Matrix and health stay in the list, and the field, the groups, the keyboard and the "copy
     command" do not change. (b) The indicator on the right becomes the model chip: status dot,
     `Model: <model of the open agent>` and, in mono, the instance health (`200 OK`, `503 · degradated`,
     `no connection` or `checking…`). The model comes from the same `GET …/agents/{id}` that the tab already
     makes — the tab publishes the name (for the trail) and the model (for the chip), with no new query; while
     the tab has not published, the chip shows `Modelo: —`. (c) The sign-out button appears with the label
     "Sair" ("Sign out") next to the icon, keeping the accessible name "Sair do Console", the `?` button and the
     shortcuts. Outside the agent routes the header stays exactly as before: global search, engine chip with the
     memory and sign-out with the icon only. **(CF-11)** On an agent route the token-scope seal (padlock +
     "Token global"/"Token de org") is gone, and the trail stays at the three steps described above; on the
     organisation screens the seal and the trail stay as they were.
   - **Instance state** (mono text): `Engine: 200 OK · 125 MB` with the situation of `/healthz` and the resident
     memory from `/metrics`, queried every 15 s. Without the memory, it shows only `Engine: 200 OK`; with
     `/healthz` answering 503 (a database down), it shows `Engine: 503 · degradada` in red; without an answer,
     `No connection`. It never shows "0 MB" in place of a datum that did not arrive.
   - The address of the instance (`Local :porta`) and the token scope stay in the hint (`title`) of the state
     indicator. The seal with the scope stays visible next to the state on the organisation screens; on the
     agent routes it is gone (CF-11), as in the drawing, and the scope stays only in the chip hint.
   - **Smaller widths (measured in CF-11, on an agent route):** up to 1320 px the trail shows the last two crumbs
     (agent and tab, or organisation and screen), with the first step's separator hidden so as not to start with
     "/"; at 1280 px 52 px are left between the trail and the search and nothing is cut. Up to 1200 px it shows
     only the crumb of the current screen and the spaces on the right shrink so that the indicator is not cut
     (at 1100 px 28 px are left between the brand and the search). Up to 1020 px the whole trail is gone, with
     the divider, because not even the current crumb fits next to the brand (at 900 px 8 px are left between the
     brand and the search). Up to 900 px the version and the brand name are also gone, and the search takes the
     remaining space — the token seal is already gone on an agent route; on the organisation screens it goes
     here. Below 520 px the text of the state disappears and only the status dot stays.

3. **Central workspace (fluid width, min. 1200 px):**
   - A dense container with independent scrolling, avoiding double scrolling on the page.

Below 900 px the rail enters focus mode through the layout and the manual toggle leaves the scene: the width does
not hold both states.

---

## 3. Detailed specification of each screen and component

Below, each screen is detailed with: goal, fields, API contracts (routes from HR-20 to HR-53), behaviour on
failure and states (populated, empty, loading and error).

---

### 3.1 Token login screen (`/login`)
- **Goal:** Internal authentication without end-user registration. The operator enters a token generated through
  the CLI (`poph token create`) or configured in the binary's environment variables.
- **Fields and controls:**
  - `admin_token`: Masked text field (`type="password"` with a toggle to reveal), dark `SofaInput` style.
  - `token_scope`: Scope selector (Global / Todas as Orgs ["all orgs"] or Restrito por Org ["restricted to one
    org"]).
  - `target_instance`: URL of the axum endpoint (default `http://127.0.0.1:8080`).
  - Action button: `Entrar no Console` ("Sign in to the Console", `SofaButton` primary amber variant).
- **API data:**
  - `POST /v1/auth/verify` with payload `{ token: string }`.
  - Success response: `200 OK` `{ valid: true, scope: "global" | "org", org_id: string | null, permissions: string[] }`.
- **Failure handling:**
  - `401 Unauthorized`: Inline message in red "Administrative token invalid or revoked. Check with the DevOps team or generate a new one through the CLI." ("Administrative token invalid or revoked. Check with the DevOps team or
    generate a new one through the CLI.")
  - Network failure / connection refused: Error banner "Could not reach the instance at http://127.0.0.1:8080. Check whether the poph process is running." ("Could not reach the instance at
    http://127.0.0.1:8080. Check whether the poph process is running.")
- **Storage:** The token is kept exclusively in the memory of the React client (in a session context/store) and
  sent in the `Authorization: Bearer <token>` header. **It is never persisted in `localStorage` without explicit
  authorisation**.

---

### 3.2 Organisation list (`/orgs`)
Layout of board 01 of FigCraft (`design/pop-harness-console-v2.figcraft`), CF-03b.

- **Goal:** see the organisations of the instance and of the cluster, with the node of each one and the active
  agents, and manage them (create, edit, reactivate, export, delete).
- **Header:** title "Organisations" with the count next to it; search field by name or slug; button "Atualizar"
  ("Refresh", icon only); "New organisation" ("New organisation", primary amber, global token only).
- **Bar:** tabs Todas / Ativas / Inativas (and Arquivadas ["archived"], when there are any), each with the count,
  in a segmented rail. On the right, the telemetry of the local node: connected nodes, uptime and RAM (from
  `/healthz` and `/metrics`). A datum that does not arrive disappears from the line.
- **Table (`SofaTable`):** 1 px box, 34 px header, 52 px rows. Columns: Organisation / slug (with icon), Situation,
  Node / instance, Active agents, Retention, Updated (date and version) and Actions.
  - Row with the inspector open: tonal background and name in amber (no coloured side bar).
  - Actions: "Acessar →" ("Open", in an inactive organisation "Reativar" ["Reactivate"], global token only) and
    the ⋮ menu, always visible: Ver detalhes, Editar, Exportar ("details, edit, export"), and for an inactive one
    also Acessar and Reativar; Excluir ("delete") last.
  - Organisation that lives on another node: the name is not a link, "Acessar" is disabled and the screen
    explains the node.
- **Node / instance:** comes from `instancia` (each organisation) and from `instancias` (situation of each node).
  An instance without a configured id appears as "local node". Without `instancias` (org token), the
  column shows "—".
- **Agentes ativos:** comes from `agents_active_count`. While the instance does not report the field, it shows
  "—" with an explanation in the `title`.
- **Responsive:** the secondary columns leave as the width of the list area allows, which shrinks with the drawer
  open. Retention leaves below 1000 px; Node / instance below 920 px; Updated below 760 px. The cards go from 3
  columns to 2 below 1000 px and to 1 below 640 px. Below 1100 px, the inspector drawer goes below the list.
- **Operation cards:** Matrix Synapse mirror (shows "unavailable" ["unavailable"]: the Matrix state is per
  organisation, and the cluster list does not bring that datum); Multi-tenant isolation (explanatory text);
  Useful CLI commands (`poph org list`, `poph org create --name "nome"`, `poph doctor`).
- **API data:** `GET /admin/v1/orgs?cluster=true` (one call, no per-row query), `GET /healthz` and `GET /metrics`.
  The filter by tab and text is local.
- **Differences from the drawing, by decision:** the API does not return the node address, so the telemetry does
  not show an address; there are no names of the active agents (the API returns only the count); the search has
  no `/` shortcut; the footer has no ↑↓ or ⌘↵ arrows (the keyboard shortcut that exists is Tab and Enter);
  "Criada em" ("Created at") left the table and remains in the inspector; the count of the title is neutral, as
  in the board, and not amber.
- **States:**
  - *Loading:* 5 skeleton rows with the height of the row.
  - *Empty:* "No organisation registered" with the CTA "Create first organisation" ("Create first organisation", global token only).
  - *Error:* "Could not load the organisations" with "Tentar de novo"
    ("Try again").
  - *Filter with no result:* "No organisation found" with "Limpar filtros"
    ("Clear filters").

---

### 3.2.1 Organisation side inspector (drawer of board 01b)
A 380 px drawer on the right of the list, opened when selecting the row (`InspetorOrg`), CF-05.

- **Goal:** inspect an organisation without leaving the list: identity, situation, node, state of the Matrix
  mirror, linked agents and the management actions.
- **Header:** 26 px tile with the building icon (amber outline), name in 15 px, ✕ button (accessible name
  "Fechar inspetor", "Close inspector") and, below, in 11 px mono, `slug: <slug> · version vN (ETag/If-Match)` —
  the version is the one of the `If-Match` of the changes.
- **Badges:** situation in a pill with a dot (the same tones as the list), node chip (`Primary node` when the organisation is on this instance's node, `Node <id>` when it is on a neighbour, `local node` on a
  single-node installation) and chip of the id abbreviated to 8 characters with the whole id in the `title`.
- **Command box:** `poph chat --org <slug> <slug-do-primeiro-agente-ativo>` (or `<agente>` when there is no
  active agent), in amber, wrapping, with a copy button and the announcement "Copiado" ("Copied") in `aria-live`.
- **Properties (`dl`, label on the left and value on the right, no line between the rows):** history retention
  (`config.retention_days`, "default" ["default"] when absent); Matrix mirror; allocated instance; updated at;
  created at — full dates in the active locale (`dd/mm/yyyy` in pt-BR, `mm/dd/yyyy` in en-US).
- **Matrix mirror:** from `GET /admin/v1/orgs/{org}/matrix`. `Not configured` when `connected`
  is `null` (module not configured in the instance), `Off in this organisation`
  when `enabled` is `false`, `Desconectado` when `connected` is `false` and `Conectado` when it is `true`. The
  `title` brings the lag, the isolated failures and the last failure. A failure of the route becomes
  `unavailable` with the reason in the `title` — never an invented state.
- **Linked agents (N):** cards with name, model (or "server default model") and situation, coming from the
  same single query of `GET …/agents` that the drawer already made; each card is a link to
  `/orgs/:id/agents/:agentId`. Up to 8 cards and, above that, the link "Ver todos os N agentes →" ("See all N
  agents"). An empty list says "No agent registered in this organisation."; a failure appears only in the
  block, with the reason in the `title`, without bringing the drawer down.
- **Termination of the reads:** each resource (agents and Matrix) loads on its own and always ends in ready or
  error — including through the 12 s deadline —, so the drawer never stays in "carregando…" ("loading…").
- **Fixed footer:** "Open Organisation →" primary in amber across the whole width, plus Editar, Exportar and
  Excluir (bin icon, `aria-label` "Excluir <nome>"). Editar opens `ModalOrg`, Exportar uses
  `exportarOrganizacao` + `baixarArquivo` without conversations, Excluir opens `DialogoExclusao` with
  confirmation by slug. With an organisation token the footer shows only "Open Organisation →". An organisation
  on another node disables Acessar and Editar.
- **Keyboard and focus:** the focus enters the drawer when it opens and returns to the row when it closes (the
  `Orgs` keeps the origin row); `Esc` closes, except when a menu or dialogue opened on top consumes the key
  first.
- **Differences from the drawing, by decision:**
  - the Matrix state route does not bring the space/channel, so the value is "Conectado" without `(#canal)`;
  - there is no agent latency (the card shows model and situation, which exist) nor "agent's primary node";
  - the `host:porta` address of the node does not exist in the response: the property and the chip use the
    instance id, and `local node` on a single-node installation;
  - full dates (`dd/mm/yyyy at hh:mm`) instead of "Today at 13:06", as the technical reading
    requires;
  - the footer does not repeat the hint "Esc fecha o inspetor" (it stays in the table);
  - SofaUI components keep the measurements of the library: the secondary ones are 32 px (the drawing asks for
    30) and the label is SemiBold, the copy button is 24 px (the drawing asks for 22, and `SofaIconButton` only
    has 24/28/32/36) and the property values use the real 500 weight of IBM Plex (in the FigCraft render Medium
    is synthesised, and comes out lighter).

---

### 3.3 Categories and departments of the organisation (`/orgs/:org_id/structure`)
- **Goal:** Structural management in two complementary columns: Departments (handoff destinations of the Jev) and
  Product Categories (grouping of the catalogue).
- **Column 1 — Departments of the organisation:**
  - List of departments with a unique id (`dep_general`, `dep_clinico`), description, number of linked agents and
    an `ATIVO`/`INATIVO` badge.
  - Button `+ Novo Departamento` ("+ New department") opening a modal with name and description.
  - Data: `GET/POST /v1/orgs/:org_id/departments`, `PATCH /v1/orgs/:org_id/departments/:id` (with `If-Match`).
- **Column 2 — Product categories:**
  - List of categories with slug (`ortodontia`, `implantes`), count of linked products and active status.
  - According to D-05: inactive categories hide their products from the agent's search.
  - Data: `GET/POST /v1/orgs/:org_id/product-categories`, `PATCH /v1/orgs/:org_id/product-categories/:id` (with
    `If-Match`).
- **Failure handling:**
  - On a loading failure, the side with the error shows a failure state with an independent retry, without
    blocking the other panel.

---

### 3.4 Catalogue of service agents (`/orgs/:org_id/agents`)
- **Goal:** Central point of access to the AI agents configured in the selected organisation.
- **Agent table:**
  - `Avatar and identity colour`: Circle with initials and a characteristic colour
    (8 canonical options: lime, cyan, violet, amber, blue, coral, pink, green).
  - `Nome e Slug`: Operational name and unique stable identifier in the org (`dra-beatriz`).
  - `Default department`: Default room/department where the agent's conversations are
    created.
  - `Modelo LLM`: Name of the configured model (e.g. `gemini-3.8-flash-high`).
  - `WhatsApp`: Connected number (`+55 11 98765-4321`) or badge "Desconectado" ("Disconnected").
  - `Status (D-05)`: Badge `ATIVO` (green) or `INATIVO` (dark grey). According to D-05: an inactive agent opens no
    turns and receives no messages.
  - `Actions`: Button `Edit` (navigates to the 7 tabs) and shortcut `Test
    chat`.
- **API data:**
  - `GET /v1/orgs/:org_id/agents`
  - Response: `200 OK` `[{ id, name, slug, identity_color, department_name, model_name, whatsapp_number, status, version }]`.

---

### 3.5 The seven tabs of the agent (`/orgs/:org_id/agents/:agent_id`)

The agent header is fixed across every tab, showing: Avatar, Name, Slug, Default Department, Status Badge, version
indicator (`If-Match: v4`), primary button `Salvar (v4)` ("Save") with a visual indicator of pending changes (a
pulsing amber dot when the form is dirty) and button `Test chat ↗`.

Below the header, `SofaTabSwitcher` organises the 7 functional tabs:

#### Tab 1: Instructions (`#instructions` — HR-40)
- **Layout:** Split view in two columns with a 55% / 45% proportion.
- **Left column — structured form:**
  1. *Identidade* ("Identity"): Agent name (`identity.name`), role/function (`identity.role`), company
     (`identity.company`), detailed description of the company.
  2. *Principles and inviolable rules*: dynamic list of rules with a text
     field and a Fallback Action selection (`say_dont_know`, `transfer`, `escalate`).
  3. *Escopo* ("Scope"): "What the agent does" and "What the agent does NOT do" ("What the agent does" / "What the
     agent does NOT do", 3-line textareas).
  4. *Tom de Voz* ("Tone of voice"): Language selectors (`pt-BR`, `en`, `es`), Style (`professional`, `casual`,
     `technical`, `friendly`), Emojis (`moderate`, `none`, `free`), Format (`simple_lists`, `free_text`,
     `tables`) and additional restrictions.
  5. *Ferramentas Habilitadas (D-04)* ("Enabled tools"): real toggles that filter the list of tools sent to the
     LLM provider (`consultar_base`, `buscar_produtos`, `enviar_arquivo`, etc.).
  6. *Extra instructions*: free textarea for operational exception guidelines.
- **Right column — preview of the composed prompt in Markdown:**
  - Monospace code box that shows in real time the markdown the server compiles (`instructions_markdown`), with
    soft syntax highlighting and the button "Refresh preview".
- **API data and concurrency (`If-Match`):**
  - Read: `GET /v1/orgs/:org_id/agents/:id/instructions`
  - Write: `PATCH /v1/orgs/:org_id/agents/:id/instructions` with the `If-Match: "{version}"` header.
  - Version conflict handling (`412 Precondition Failed`):
    - Opens the `VersionConflictModal` with a side-by-side diff (Version on the Server vs Local Draft).
    - Options: "Descartar e Recarregar vX" ("Discard and reload vX"), "Copiar Rascunho para Clipboard" ("Copy
      draft to clipboard") or "Forced overwrite (increment version)".

#### Tab 2: Knowledge base & RAG (`#knowledge-base` — HR-41)
- **Goal:** Management of the agent's knowledge excerpts, metrics of the local vector index and a tool to test
  hybrid retrieval.
- **RAG metrics bar:**
  - Total of indexed chunks, vector dimension (384d int8), chunker version (~350 characters / 80 overlap
    according to D-09) and index status (`UP TO DATE` or `REINDEX NEEDED`).
  - Action button: `Reindexar Agente` ("Reindex agent", `POST /v1/orgs/:org_id/agents/:id/reindex`).
- **Left column — groups and excerpts:**
  - List of knowledge groups linked to the agent.
  - Item editor with a **hard 1000-character counter**:
    - Visual progress bar that goes from green to amber (> 800 characters) and red (> 950 characters).
    - Hard block on submission when it exceeds 1000 characters.
- **Right column — hybrid test search (Vector + FTS5):**
  - Field to type test questions and simulate the engine's retrieval.
  - Display of the Top-3 with normalised relevance scores, source indication and a clear label when the item
    stayed below the cut threshold (`0.70`).
- **API data:**
  - `GET /v1/orgs/:org_id/knowledge-bases`
  - `POST/PATCH/DELETE /v1/orgs/:org_id/knowledge-bases/:id/items` with `If-Match`.
  - `POST /v1/orgs/:org_id/agents/:id/test-search` `{ query: string, top_k: number }`.

#### Tab 3: Products (`#products` — HR-42)
- **Goal:** Catalogue of products linked to the agent with immutable prices and conditions.
- **Mandatory business rule (PRD §7.2 and §9):** Price, deadlines and financial conditions are typed and
  structured fields that come exclusively from the official database. The LLM does not calculate or invent
  prices: it reads the structured answer of the `buscar_produtos` tool.
- **Dense product table:**
  - Columns: `SKU / Code` ("code"), `Product / Service`, `Categoria`, `Official price / Conditions` ("official
    price / conditions"), `Aliases / Synonyms`, `Status`, `Actions`.
  - Display of aliases, fundamental for search by intent (e.g. "aparelho transparente", "invisalign").
- **API data:**
  - `GET/POST /v1/orgs/:org_id/products`, `PATCH/DELETE /v1/orgs/:org_id/products/:id`.
  - `GET /v1/orgs/:org_id/agents/:id/products` (links).

#### Tab 4: File library (`#files` — HR-43 / HR-24)
- **Goal:** Management of the files and media the agent is allowed to send through the `enviar_arquivo(id)` tool
  during the service.
- **Drag & drop upload zone:**
  - Support for PDF, DOCX, XLSX, PPTX and images (JPEG, PNG, WEBP).
  - Hard limit of **16 MB per file**.
- **Table of the agent's files:**
  - Columns: `File name`, `MIME type`, `Size`, `SHA-256`, `Text extraction`
    ("text extraction"), `Description for the LLM` ("description for the LLM"), `Actions`.
  - *Text extraction:* Shows the count of characters extracted in an isolated process. If the PDF is scanned
    (no OCR), it shows a yellow warning badge: "PDF without text (no OCR)".
  - *Description for the LLM:* Critical metadata that is injected into the system prompt to guide the model on when
    to send the file.
- **API data:**
  - `GET /v1/orgs/:org_id/agents/:id/files`
  - `POST /v1/orgs/:org_id/agents/:id/files` (multipart/form-data up to 16 MB).
  - `DELETE /v1/orgs/:org_id/agents/:id/files/:file_id`.

#### Tab 5: Routing & human handoff (`#routing` — HR-43)
- **Goal:** Configuration of the human forwarding based on the Jev's decisions (Gates G1 and G4).
- **Section 1 — Default department:** Select of the org's default department where the conversation starts.
- **Section 2 — Human service (Gates G1/G4):**
  - Toggle to activate the human handoff.
  - Select of the destination human department (`v1_agents.human_handoff_department_id`).
  - Warning of the prior risk guidance text (product ingestion, venomous animals, health emergency).
- **Section 3 — Transfer reasons (`jev_json.situacoes_de_handoff`):**
  - List of up to 15 free-text reasons (max. 300 characters each) sent straight to the prompt of the Jev G1.
  - *Where it is written:* in the agent's Jev JSON (`agents.jev_json.situacoes_de_handoff`), which is what the
    engine reads (`poph_jev::situacoes_do_agente`, called in the turn). `scope.handoff.reasons` was the address in
    POP Atende V1; in the Harness, writing there does not change the service. The other keys of the `jev_json`
    (farewell, gates) are preserved on the write.
- **Explicit record of decision D-06:** Informative card highlighting that routing rules by intent
  (keywords/regex) were discontinued in V1.

#### Tab 6: Integrations (`#integrations` — HR-44)
- **Goal:** Management of the WhatsApp connection (Evolution API) and configuration of external plugins through a
  dynamic manifest.
- **WhatsApp (Evolution API):**
  - Status panel: green badge `CONECTADO`, E.164 phone number, instance name, webhook latency.
  - Action buttons: `Pausar Atendimento` ("Pause service", suspends the automatic answers), `Disconnect Instance` ("Disconnect instance", with confirmation) and `Ver Logs Webhook` ("See webhook logs").
  - New connection: Modal with a QR Code generated by Evolution (data URL), the code round (`count`) and an
    alternative pairing code by digits. *Evolution v2 does not report the validity of the QR* (`expira_em` is
    always null): there is no countdown; the screen warns that the code rotates on its own (~20 s per round) and
    offers "Generate another QR".
- **External plugins (HR-25 / HR-44):**
  - Dynamic rendering of the form from the JSON Schema provided by the plugin manifest (proven with the example
    plugin `poph-plugin-echo`).
  - Mandatory masking of credentials and secret keys (`type="password"`).

#### Tab 7: Model & Jev (`#model-jev` — HR-45)
- **Goal:** Fine parametrisation of the AI runtime, the LLM provider and the mathematical thresholds of the 8 Jev
  Gates.
- **LLM and RAG parameters:**
  - Provider (local antigravity2api), LLM model, temperature (slider 0.0 to 2.0 with a numeric value), message
    grouping window (batching in seconds, default 2.0s), maximum context (tokens).
  - RAG parameters: retrieval top-k (default 3) and minimum relevance cut (default 0.70).
- **Table of the 8 Jev Gates (G1–G8):**
  - Structured table with: `Gate ID`, `Role in the turn` ("role in the turn"), `Status (Toggle)`, `Confidence threshold (0.00–1.00)` ("confidence threshold"), `minimum margin` and
    `Obrigatoriedade V1` ("V1 mandatory").
  - Concise explanation and visible default values for each gate:
    - *G1:* Transfer to a human and health risk (0.60 / 0.10)
    - *G2:* Wait more or process now (0.70 / 0.10)
    - *G3:* Needs the base, products or nothing / greeting (0.75 / 0.10)
    - *G4:* Which department receives the transfer (0.65 / 0.10)
    - *G5:* Resolution of an ambiguous product (0.70 / 0.10)
    - *G6:* Audit of the answer before sending (0.80 / 0.10)
    - *G7:* Anti prompt injection and jailbreak (0.75 / 0.10)
    - *G8:* Closing a conversation without spending LLM (0.80 / 0.10)

---

### 3.6 Full test chat (`/orgs/:org_id/agents/:agent_id/test-chat` — HR-46)
- **Goal:** Homologation and interactive functional test environment of the agent, faithfully reproducing the
  WhatsApp experience with real-time debugging tools.
- **Session sidebar (280 px):**
  - Highlighted button at the top: `+ New conversation (memory reset)` ("+ New conversation (memory reset)",
    `POST /v1/orgs/:org_id/agents/:id/test-chat`).
  - List of previous conversations with id, preview of the last message, timestamp and status badge (`Ativa`
    ["active"] or `Transferida` ["transferred"]).
- **Central conversation area:**
  - **Message balloons:** Customer (dark blue on the right), Agent (dark grey on the left).
  - **Real-time SSE streaming:**
    - Display of text deltas token by token with a blinking cursor `▌`.
    - Indicator of a tool call in progress: `⚙ Executando ferramenta: buscar_produtos(alinhador)...` ("Running
      tool").
  - **Turn cancellation button:** Red button visible during streaming `⏹ Cancelar Turno em Andamento` ("Cancel
    turn in progress"). The click aborts the SSE connection and sends a cancellation signal to the axum runtime,
    freeing the queue without holding resources.
  - **Attachments and media:** Support for sending images (processed multimodally by the LLM) and PDF/Office
    documents (with isolated text extraction). Files sent by the agent appear as download cards with a preview.
  - **State of a transferred conversation:**
    - When the Jev G1 triggers the human handoff, the input area is blocked and replaced by the amber transfer
      banner:
      - Handoff destination (`Clinical Support & Emergency` — "Clinical support & emergency").
      - Reason detected by the Jev and confidence level (e.g. `Dor aguda intensa / sangramento bucal — 94.2%`).
      - Action button: `Reabrir Atendimento da IA nesta Conversa` ("Reopen the AI service in this conversation",
        `POST /reopen`), which unlocks the conversation and lets the agent answer again.
  - **Telemetry access button:** In each agent turn, a subtle button `See Why (Turn #N) ↗` ("See why (turn
    #N)") opens the side diagnostic Drawer.

---

### 3.7 Side panel of the "Why" per turn (Drawer — HR-47)
- **Goal:** Complete mathematical and operational explainability of each agent turn. It opens sliding from the
  right over the test chat without losing the conversation context.
- **Telemetry header:**
  - Turn identifier (`Turno #1042-3`), ISO 8601 timestamp, total answer duration in milliseconds (`1.240 ms`),
    estimated financial cost (`$0.0018 / R$ 0,01`) and total tokens consumed (`1.960 tokens`).
- **Section 1 — Decisions of the Jev Gates:**
  - Individual cards for each gate invoked in the turn, showing: Decision/Choice, percentage confidence, winning
    margin over the second option, probabilities and latency in ms.
- **Section 2 — RAG context & catalogue retrieved:**
  - List of excerpts and products returned to compose the turn context, with item/product name, link to the
    official base, similarity score and cut indication.
- **Section 3 — Tools invoked (Tool Calls):**
  - Name of the tool executed, arguments passed in formatted JSON, return payload received and execution time in
    milliseconds.
- **Section 4 — Latency timeline (Waterfall):**
  - Horizontal chart detailing the times of each consecutive step:
    1. Jev gating (concurrent Gates G1/G2/G3): ~275 ms
    2. Hybrid vector RAG search: ~42 ms
    3. LLM Time-to-First-Token (TTFT): ~480 ms
    4. Full output streaming: ~443 ms
- **Section 5 — Token telemetry:**
  - Breakdown of prompt tokens, completion tokens and cost calculation per model.

---

### 3.8 Operational panel of the instance (`/operation` — HR-48)
- **Goal:** Observability, governance of the cluster nodes, plugin supervision and migration/backup tools.
- **Instance health tab (`#health`):**
  - Real-time metric cards (`/metrics` and `poph doctor`):
    - *process RSS memory*: Measurement in MB against Target M3 (≤ 150 MB with 10
      thousand idle agents).
    - *Filas de Mensagens* ("message queues"): Number of pending messages in `inbox` and `outbox`.
    - *internal latency*: p50 and p95 percentiles in milliseconds against Target M7 (≤ 2 ms
      p50 / ≤ 5 ms p95).
    - *Agentes Carregados* ("loaded agents"): Total of agents allocated in RAM.
- **Cluster topology tab (`#cluster`):**
  - Visualisation of the static configuration of `cluster.toml` (D12).
  - Table with every peer instance: ID, HTTP URL, mapped organisations, connectivity status (green when
    reachable, red on timeout) and network latency between nodes.
- **External plugins tab (`#plugins`):**
  - Table of the plugin process supervisor (HR-25): binary name, operating-system PID, status (`RUNNING`,
    `STOPPED`), automatic restart counter and RSS consumption in MB.
- **Migration & backup tab (`#migration`):**
  - *POP Atende importer (HR-52):* Form with POP Atende URL and read token, a button to run a **parity Dry-Run**
    with a prior compatibility report (importable fields vs discarded fields according to D-06) and an
    idempotent import button.
  - *Organisation export (HR-53):* Button to generate a complete backup package `.poph-org` (encrypted SQLite
    database, blobs and indexes) and a restorer for clean instances.

---

## 4. Global modals and cross-cutting UX mechanisms


### 4.1 Unsaved changes modal (`UnsavedChangesModal`)
- **Trigger:** Fired by the React Router navigation hook whenever the operator tries to change tab, select
  another agent or leave the screen with forms in the "dirty" state.
- **Behaviour:** Blocks the transition and shows a centred dialogue:
  - Title: "Unsaved Changes" ("Unsaved changes")
  - Summary of the recently modified fields.
  - Actions:
    - `Discard changes`: Clears the local draft and proceeds with the navigation.
    - `Cancel navigation`: Closes the modal and keeps the operator exactly in the form
      where they were.
    - `Salvar e Sair` ("Save and leave"): Runs the save through the API with `If-Match` and, after success,
      navigates to the destination.

### 4.2 Destructive action confirmation modal (`DestructiveConfirmModal`)
- **Trigger:** Deletion of organisations, deletion of agents, removal of files from the library or permanent
  unlinking of WhatsApp instances.
- **High-friction mechanism:** To prevent operational accidents, the red confirmation button stays strictly
  disabled until the operator types exactly the slug or identifier of the resource (e.g. type `dra-beatriz`).
- **Keyboard:** `Esc` cancels the operation and closes the modal.

### 4.3 Global error handling and skeletons
- **Zero Cumulative Layout Shift (CLS):** While the data of agents, tables and metrics is loaded through the API,
  the interface shows skeletons (`Shimmer`) that reproduce exactly the grid, height and spacing of the final
  rows, preventing visual jumps in the rendering.
- **Critical storage error (500):** In case of a SQLite database failure or an internal axum error, the screen
  renders a detailed technical card with the exact stacktrace, the path of the affected file and direct
  recovery action suggestions (e.g. run `poph doctor` or restore a backup).

### 4.4 Interface language (i18n — pt-BR / en-US)

- **Scope:** the Console interface only. The Rust server, CLI output, logs and free-form server messages keep
  their original language.
- **Locales:** `en-US` (default when nothing is stored) and `pt-BR`. `navigator.language` is never read, so the
  first screen is always the same for every operator.
- **Persistence:** `localStorage["poph-console.locale"]`, read and written inside `try/catch`; when the storage is
  unavailable the Console keeps working in memory.
- **Switcher:** a compact `PT | EN` control in the top bar (`.poph-topbar__actions`, immediately before the
  shortcuts button) and at the top of the login block, aligned with the brand. Switching re-renders the open
  screen in place and updates `<html lang>` and `document.title`; there is no reload and no navigation.
- **Catalogs:** `console/src/i18n/` holds `types.ts` (locale, params, formatter signatures), the store in
  `index.ts` (`getLocale`, `setLocale`, `translate`, `useI18n`, `useLocale`, `I18nProvider`, `LOCALES`),
  `catalog.ts` (18 domains and the `domain.key` type) and `format.ts` (`formatDate`, `formatDateTime`,
  `formatTime`, `formatNumber`, `formatCurrency`). Each English module is typed from the Portuguese one, so a
  key that exists in only one locale fails `tsc`; placeholders must match in both.
- **Component contract:** a screen reads text through `useI18n()` (`t("domain.key", params)`) and never keeps a
  translated string as a module constant, otherwise the switch would not reach that string.
- **Server text:** API messages, plugin names and titles declared in an integration manifest are shown exactly as
  received, never translated.

---

## 5. Accessibility guidelines and keyboard navigation

The Console is a tool for prolonged daily work and must fully meet the **WCAG 2.1 level AA** standard:

1. **Visible focus and contrast:** Every focusable element (buttons, inputs, tabs, table links) has a 2 px focus
   outline in `--pop-accent` (`#F5A623`) or `--pop-blue` (`#3B82F6`) with a 2 px offset, guaranteeing a minimum
   contrast of 3:1 on dark surfaces.
2. **Full keyboard navigation:**
   - `Tab` and `Shift+Tab`: Logical sequential navigation through every interactive control.
   - `Enter` / `Space`: Activation of buttons, checkboxes and expansion of items.
   - `Esc`: Immediately closes modals, drawers and dropdown menus.
   - `Ctrl+S` / `Cmd+S`: Universal shortcut to trigger the "Salvar" button on the active tab with a dirty form.
   - `Alt+1` to `Alt+7`: Quick switch between the 7 tabs of the agent.
   - `Alt+N`: Shortcut to create a new conversation in the Test Chat.
   - `?`: Opens a modal with a summary of every keyboard shortcut of the Console.
3. **ARIA landmarks and screen readers:**
   - Sidebar marked with `role="navigation"` and `aria-label="Main navigation"` ("Main navigation").
   - Central area marked with `role="main"`.
   - Why drawer marked with `role="complementary"` and `aria-label="Turn Diagnostics"` ("Turn diagnostics").
   - Chat streaming marked with `aria-live="polite"` for accessible updating of new message deltas without
     polluting the speech.

---

## 6. API route mapping and failure handling (HR-20 to HR-53)

| Screen / Resource | HTTP route of the API (axum) | Method | Headers / Payload | Success response | Failure handling in the UI |
|---|---|---|---|---|---|
| **Login** | `/v1/auth/verify` | `POST` | `{ token }` | `200 OK` `{ valid, scope, org_id }` | Inline error in red highlighting a revoked or invalid token |
| **Orgs** | `/v1/orgs` | `GET` | `?cluster=true` | `200 OK` `[{ id, name, slug, ... }]` | 503 banner with the unreachable node marked and a retry button |
| **New Org** | `/v1/orgs` | `POST` | `{ name, slug, retention_days }` | `201 Created` `{ org }` | 409 error if the slug already exists; highlight on the field |
| **Categories** | `/v1/orgs/:id/product-categories` | `GET / POST` | `{ name, slug }` | `200 OK / 201 Created` | Inline error in the creation modal |
| **Departments** | `/v1/orgs/:id/departments` | `GET / POST` | `{ name, description }` | `200 OK / 201 Created` | Inline error in the creation modal |
| **Agents** | `/v1/orgs/:id/agents` | `GET` | — | `200 OK` `[{ agent }]` | Loading skeletons; error card with retry |
| **Instructions** | `/v1/orgs/:id/agents/:ag_id/instructions` | `GET / PATCH` | `If-Match: "{v}"`, `{ structured }` | `200 OK` `{ markdown, version }` | `412 Precondition Failed` opens `VersionConflictModal` |
| **RAG base** | `/v1/orgs/:id/knowledge-bases` | `GET` | — | `200 OK` `[{ base, items }]` | Shows the empty state or an error with a reload button |
| **Reindex** | `/v1/orgs/:id/agents/:ag_id/reindex` | `POST` | — | `202 Accepted` `{ status: "indexing" }` | Indexing badge in progress with polling every 2s |
| **Products** | `/v1/orgs/:id/products` | `GET / POST` | `{ sku, name, price, ... }` | `200 OK / 201 Created` | Table with filter; 400 error if the official price is missing |
| **Files** | `/v1/orgs/:id/agents/:ag_id/files` | `POST` | `multipart/form-data` | `201 Created` `{ file_id, hash, chars }` | Immediate rejection if > 16 MB or the extension is blocked |
| **Routing** | `/v1/orgs/:id/agents/:ag_id/routing` | `GET / PUT` | `If-Match: "{v}"`, `{ department_id, ... }` | `200 OK` `{ config, version }` | 412 error if a concurrent version was changed |
| **WhatsApp QR** | `/v1/orgs/:id/integrations/whatsapp/qrcode` | `GET` | — | `200 OK` `{ qrcode_base64, timeout }` | Polling every 5s; warning if the instance does not come up |
| **Plugins** | `/v1/plugins` | `GET / POST` | Plugin config | `200 OK` `[{ pid, status, rss }]` | Supervisor marks a stopped process in grey/red |
| **Chat Start** | `/v1/orgs/:id/agents/:ag_id/test-chat` | `POST` | `{ reset_memory: true }` | `201 Created` `{ session_id }` | Creates a reset session in the side list |
| **Chat SSE** | `/v1/orgs/:id/agents/:ag_id/test-chat/events` | `GET` | `session_id` | `text/event-stream` (deltas, tools, end) | Disconnection cancels the turn; a timeout shows an error badge |
| **Chat Reopen**| `/v1/orgs/:id/test-chat/:sess_id/reopen` | `POST` | — | `200 OK` `{ status: "active" }` | Unlocks the transferred conversation for new messages |
| **Telemetry** | `/v1/orgs/:id/turns/:turn_id/telemetry` | `GET` | — | `200 OK` `{ jev, rag, tools, latency }` | Drawer shows skeletons while it fetches the turn details |
| **Health/Metrics**| `/metrics` and `/v1/health` | `GET` | — | `200 OK` `{ rss, queues, p50, p95 }` | Real-time update with a visual indicator |
| **Import POP**| `/v1/migration/import-popatende` | `POST` | `{ url, token, agent_id, dry_run }` | `200 OK` `{ report, parity }` | Detailed compatibility report before writing |

---

## 7. Catalogue of screens and exported evidence

The high-fidelity frames of the original drawing are not part of this repository.


---

## 8. Acceptance criterion and handoff to engineering

This specification fully meets the requirements of task HR-37 and unlocks the development of the subsequent
tasks:
