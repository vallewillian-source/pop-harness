# Assistant contract

This document is the contract of the `assistant` module of the Harness: the screen portrait, the client
actions, the `ui.request`/`ui-results` exchange, the SSE events, the approval tray, the access levels and
the token budget. It is the contract the routes and the Console implementation follow; it changes no code.

The module is called `assistant` in this repository. Product name, avatar and copy are configuration
outside this contract. Every route below lives under `/admin/v1/orgs/{org}/assistant` and is scoped to one
organization. With `[assistant].enabled = false`, every assistant route answers `404`.

## Routes introduced by later tasks

The assistant routes do not exist yet. This table marks where each one enters, so every route this
document uses is either already registered in `docs/reference/api.md` or identified here:

| Route | Introduced by | Purpose |
| --- | --- | --- |
| `POST /admin/v1/orgs/{org}/assistant/threads` | PB2-02 | Creates a thread owned by the caller (`channel = 'assistant'`). |
| `GET /admin/v1/orgs/{org}/assistant/threads` | PB2-02 | Lists the caller's threads. |
| `PATCH /admin/v1/orgs/{org}/assistant/threads/{thread_id}` | PB2-02 | Renames or archives a thread. |
| `DELETE /admin/v1/orgs/{org}/assistant/threads/{thread_id}` | PB2-02 | Removes a thread. |
| `POST /admin/v1/orgs/{org}/assistant/threads/{thread_id}/messages` | PB2-02 | Opens a turn and answers `text/event-stream`. |
| `POST /admin/v1/orgs/{org}/assistant/turns/{turn_id}/ui-results` | PB2-02, consumed by PB2-03 | Delivers the console answer to one `ui.request`. |
| `POST /admin/v1/orgs/{org}/assistant/turns/{turn_id}/cancel` | PB2-02 | Cancels the turn and drops a pending `ui.request`. |
| Tray read and approve | PB2-06 | Reads the thread tray and executes the selected items. The exact paths are registered in `docs/reference/api.md` by PB2-06. |

## 1. Screen portrait (`@screen` grammar)

The portrait is a compact, line-oriented text description of the screen the person is on and of the
affordances the caller may use. It comes from the console's affordance registry, never from HTML or from
the DOM tree: the model sees semantic ids and labels, not a free selector.

### 1.1 Header

```text
@screen <route-id> [scope="…"] (lvl <read|write|admin>)
```

- `route-id` is the stable console route, such as `agents.instructions` or `inbox.conversation`; it is not a
  URL.
- `scope` optionally narrows the route to the resource open on it, such as `scope="agent:bia"`.
- `lvl` is the caller's effective level from the token: `read`, `write` or `admin`. `platform` is never an
  assistant level.

### 1.2 Affordance lines

One line per affordance, in the visual order of the screen. A control other than a commit appears only
when it is **visible and enabled**. A `commit` is always listed while it is visible, even when it cannot
run yet, so the model learns the action exists; its line carries `(disabled)` until it becomes
actionable. Kinds:

| Kind | Line |
| --- | --- |
| `f` | form field |
| `t` | tab |
| `b` | button |
| `c` | commit |
| `l` | list |
| `nav` | navigation |

Field forms:

```text
f <id> text "<label>" ="<first 60 chars>" (<n>c)
f <id> select "<label>" =<value> [a|b|c]
f <id> toggle "<label>" =on|off
f <id> number "<label>" =<value>
```

- A text field carries at most the first 60 characters of its value and `(<n>c)`, where `n` is the full
  character count. The full value comes only from `ui_read`.
- A select carries the current value and the available options in square brackets, in order.
- A toggle carries `on` or `off`.

Button and tab:

```text
b <id> button "<label>"
t <id> tab "<label>"
```

A tab carries ` [active]` when it is the selected one.

Commit:

```text
c <id> commit "<label>" risk=R1|R2|R3
```

A commit carries ` (dirty)` while the form has unsaved changes, ` (disabled)` while it cannot run yet,
and ` destructive` for archive, delete, disconnect and equivalents, for example:

```text
c save commit "Save instructions" risk=R1 (disabled)
c save commit "Save instructions" risk=R1 (dirty)
c archive commit "Archive assistant" risk=R3 destructive
```

List:

```text
l <id> list <total> "<label>": first, five, items
```

The line shows the first five items, each at most 40 characters, followed by `+<n> more` where `n` is the
number of remaining items. The full list is available only through `ui_read`.

Navigation is always the last line:

```text
nav inbox agents knowledge channels team products company help
```

It lists only the routes the current level can open, in that order.

### 1.3 Worked portrait

```text
@screen agents.instructions scope="agent:bia" (lvl write)
f name text "Name" ="Bia Attendant" (13c)
f tone select "Tone" =casual [formal|casual|technical]
f greeting text "Greeting" ="Hello! I am Bia, the assistant for the plans team, and I can" (72c)
f handoff toggle "Transfer to a human" =off
t instructions tab "Instructions" [active]
t advanced tab "Advanced"
b preview button "Preview"
l tools list 8 "Enabled tools": knowledge search, product search, send file, transfer, cart add +3 more
c save commit "Save instructions" risk=R1
c archive commit "Archive assistant" risk=R3 destructive
nav inbox agents knowledge channels team products company help
```

This portrait estimates to 179 tokens by the method of section 1.5.

### 1.4 Diff

After an action, the console sends only the **diff** of the portrait: `+` for an added line, `~` for a
changed line and `-` for a removed line, each one in the same grammar. The model does not receive a new
full portrait unless it calls `ui_read({screen: true})`.

For example, after one batch that selects `formal`, clicks the Advanced tab and fills the company field,
the console answers with:

```text
~ f tone select "Tone" =formal [formal|casual|technical]
~ t advanced tab "Advanced" [active]
+ f company text "Company" ="Acme" (4c)
- b preview button "Preview"
~ c save commit "Save instructions" risk=R1 (dirty)
```

### 1.5 Token budget

The serializer estimates the cost of a portrait as `ceil(chars / 4)` plus one per line, where `chars` is
the number of characters of that line. The estimate is part of the serializer, not a separate test helper,
and it is computed for every portrait and every `ui_read` answer.

- Across the instrumented screens, the median is **≤ 800** estimated tokens and the p95 is **≤ 2,000**.
- Each instrumented screen also has its own ceiling, `[assistant].token_budget` (default 800). The screen
  test fails when the portrait is above its ceiling.
- `ui_read` is counted in the same sampling; a read that makes a scenario exceed the budget fails the test
  just like a portrait would.

## 2. Actions (`ui_act`)

```text
ui_act({actions: [Action], call_limit?})
```

`Action` is one object per step of the batch:

| `type` | Fields | Effect |
| --- | --- | --- |
| `focus` | `id` | Focuses the field or control. |
| `fill` | `id`, `value` | Replaces the value of a text or number field. |
| `select` | `id`, `value` | Chooses one option of a select. |
| `toggle` | `id`, `value` | Sets the switch to `on` or `off`. |
| `click` | `id` | Clicks a button or tab. A `commit` is intercepted (below). |
| `navigate` | `route` | Opens a console route id. |
| `scroll` | `direction` | Scrolls the content area `up` or `down`. |
| `highlight` | `id`, `tip` | Shows the tip next to the element; it never acts. |
| `wait_for` | `screen` | Resolves when that screen's route is active. |

Every action carries the `id` of the affordance it targets, except `navigate` (`route`), `scroll`
(`direction`) and `wait_for` (`screen`).

Rules:

- `highlight` never acts. It shows the tip next to the element and leaves the screen unchanged.
- `wait_for({screen})` resolves when the route of that screen is active, with the same 10 s ceiling as a
  client call.
- A `commit` click is **never executed by the tool**. It returns a tray candidate (`id`, `summary`, `diff`,
  `risk`, `destructive`) and the console stores it in the thread tray. The write happens only after
  approval.
- The batch executes in order and stops at the first failed action. The result reports the zero-based
  index of the failed action and the diff of what was already done; no later action runs.
- One turn carries at most `call_limit = 12` client calls, counted across `ui_act` and `ui_read`. A call
  beyond the counter answers `call_limit_exceeded` and does not run.

## 3. Reading (`ui_read`)

```text
ui_read({id})
ui_read({screen: true})
```

- `ui_read({id})` returns the full value of one affordance: a text beyond 60 characters, the options of a
  select, or the hidden lines of a list.
- `ui_read({screen: true})` returns the full portrait, without the 60-character cut and without the
  five-item list rule.
- The output is still compact text in the same grammar as section 1.
- The read counts as a client call and against the same budget sampling as the portrait.

## 4. Exchange and SSE

A thread owns one conversation with `channel = 'assistant'`, outside the Inbox. A message to a thread
opens a turn regardless of the Inbox status of that conversation: `closed` and `transferred` do not stop
the assistant from answering.

### 4.1 `ui.request` and `ui-results`

The turn emits `ui.request {call_id, actions}` over SSE and suspends the tool call. The console executes
the batch and answers:

```text
POST /admin/v1/orgs/{org}/assistant/turns/{turn_id}/ui-results
{ "call_id": "…", "outcome": "ok", "snapshot_diff": "…", "error": null }
```

| Field | Content |
| --- | --- |
| `call_id` | Opaque id of the pending client call, unique inside the turn. |
| `outcome` | `ok`, `unavailable`, `stale`, `refused` or `timeout`. |
| `snapshot_diff` | Optional diff of the portrait in the grammar of section 1.4. |
| `error` | Optional object; a failed batch carries `code`, `message` and the zero-based `index` of the failed action. |

| `outcome` | Meaning |
| --- | --- |
| `ok` | The batch ran, or a commit was stored as a tray candidate. |
| `unavailable` | The screen or the affordance is not registered in the console. |
| `stale` | The screen changed since the portrait; nothing ran or the item became stale. |
| `refused` | The caller's level or a policy refused the action; nothing ran. |
| `timeout` | No result arrived within the call timeout; the server produced it. |

Rules:

- One result per `call_id`. A repeated `call_id` is accepted once and answered with the first outcome.
- A result for an unknown call answers `409`.
- A call times out after `[assistant].call_timeout_ms` (default 10,000 ms). The tool then returns a
  `timeout` outcome the model can read and decide on; a late answer does not resume that turn.
- Cancelling the turn, by client disconnect or by `POST …/turns/{turn_id}/cancel`, drops the pending call.
  A result for a dropped call is unknown and answers `409`.
- The console never chooses an affordance by DOM selector: the `id` must be one the portrait published.

### 4.2 SSE events

The turn stream is one `text/event-stream` per turn. It does not support `Last-Event-ID` replay: a turn has
a single stream. It carries `cache-control: no-cache`, `x-accel-buffering: no` and a heartbeat comment
every 10 s, as the test chat does.

| Event | Payload | When |
| --- | --- | --- |
| `message.start` | `thread_id`, `turn_id`, `message_id` | First, after the user message is stored. |
| `message.text` | `delta` | Each piece of the model answer, in order. |
| `tool.start` | `id`, `tool` | A server-side tool started executing. |
| `tool.end` | `id`, `tool`, `state` | The server-side tool finished; `state` is `ok`, `failed`, `timeout` or `cancelled`. |
| `ui.request` | `call_id`, `actions[]` | The model asked for a client batch; the turn is suspended. |
| `tray.update` | `thread_id`, `items[]` | A tray item was created, became stale, was applied or failed. |
| `message.end` | `state`, `reason`, `timings`, `tokens`, `resources[]` | Last event of a turn that started. |
| `error` | `code`, `message` | The turn could not start. |

`message.end` carries the final state (`done`, `failed` or `skipped`; a cancelled turn ends `failed`), the
reason when there is one, the timings and the token counts. `error` is the only event of a turn that never
opened.

`resources` is an array with at most 10 entries, one per row the `query` tool returned during the turn; it
is an empty array when the turn used no read tool. Each entry carries `kind`, `ref`, `title` and `subtitle`,
and `title` and `subtitle` hold at most 80 characters each. The field is additive and optional for old
clients.

#### Tool events

`tool.start` and `tool.end` report tools the server executes. `id` is opaque and generated by the server
for the turn (a per-turn counter: `tool-1`, `tool-2`, ...); it is not derived from the model's `call_id`,
from the arguments or from any conversation data. The payload carries only the keys listed in the table;
it never carries arguments, results, error text, client ids, phone numbers, names or other conversation
data.

`tool` is one of the closed categories:

| `tool` | Server tools |
| --- | --- |
| `query` | `query` |
| `knowledge` | `consultar_base` |
| `products` | `buscar_produto` |
| `cart` | `cart_add_item`, `cart_remove_item`, `cart_summary`, `cart_clear` |
| `files` | `enviar_arquivo` |
| `flow` | `fluxo_iniciar`, `fluxo_executar_acao`, `fluxo_abandonar`, `atendimento_encerrar` |
| `transfer` | `transferir` |
| `http` | any HTTP tool declared in `[http_tools]`; the configured tool name is never published |
| `other` | any other or future server tool |

`state` at `tool.end` is one of `ok` (the tool ran and returned), `failed` (the tool returned an error,
including argument and execution errors), `timeout` (a server-side tool timeout, such as the `timeout_ms`
of an HTTP tool) or `cancelled` (the turn stopped while the tool was still running: a turn timeout, an
error that ended the turn or a cancellation).

What counts as a server tool: a tool the server actually runs: `query` in the assistant channel, enabled
registry tools and configured HTTP tools. Client tools (`ui_act` and `ui_read`, which emit `ui.request`)
do not emit `tool.start` or `tool.end`. Calls refused before execution (action guard, per-message call
limit, tool outside the turn, disabled or unknown tool, terminal tool already executed) do not emit a
pair either. A call that starts and is later refused internally still receives its `tool.end` with
`failed`.

While the connection stays open, every `tool.start` has exactly one `tool.end` with the same `id` and
`tool`, and its `tool.end` always precedes `message.end` or `error`; a turn that stops while a tool is
running closes that tool with `state: "cancelled"` before `message.end` or `error`. Tools execute one at
a time per turn in the order the model called them. On the client, `message.end`, `error` or a stream
close/drop clears every open tool; the server does not guarantee delivery after the connection drops.
Clients that do not know these events ignore them.

## 5. Approval tray

### 5.1 Item

| Field | Type | Meaning |
| --- | --- | --- |
| `id` | string | Tray item id; the idempotency key of the approval. |
| `thread_id` | string | Thread that owns the tray. |
| `turn_id` | string | Turn that produced the item. |
| `kind` | `ui` or `server` | Interface commit or server batch. |
| `affordance_id` | string or null | The commit affordance for `ui`; null for `server`. |
| `summary` | string | One line that describes the change. |
| `diff` | string | Portrait diff in the grammar of section 1.4. |
| `risk` | `R1`, `R2` or `R3` | Classification from console code, never from the model. |
| `destructive` | boolean | Archive, delete, disconnect and equivalents. |
| `state` | `pending`, `applied`, `stale` or `failed` | Current state of the item. |
| `created_at`, `updated_at` | timestamps | Creation and last change. |
| `applied_at` | timestamp or null | When the item was applied. |

### 5.2 Tray behaviour

- One tray per thread, not per turn: pending items survive across turns of the same thread.
- The bar shows `N changes ready`, where `N` is the number of pending items.
- Expanding the tray shows each item with its diff and lets the person uncheck items.
- `approve` executes the selected items in order, once each. Approval is idempotent per item id: sending
  the same item id again does not execute it a second time.
- `approve all` selects every pending item.
- A `commit` click adds a `ui` item. Knowledge base and product import from an attachment add a `server`
  item to the same tray.
- Every state change emits `tray.update`.

### 5.3 Risk and reauthentication

- R1 is approved with one click. R2 is approved the same way; the assistant never escalates the risk on
  its own.
- `destructive` is separate from `risk`. Any destructive item in the tray makes the **whole tray** require
  reauthentication, including the non-destructive items selected with it.
- Reauthentication is satisfied by a JWT whose `auth_time` is at most `[assistant].reauth_max_age_s`
  (default 300 s) old.
- A missing or stale `auth_time` answers `reauth_required`, and nothing executes.

### 5.4 Execution and stale items

- Interface items run through the console's own write path: the same validation, `If-Match` and user
  session as a person clicking the button. The tray is not a second write path.
- Server items (knowledge base and product import from an attachment) run in the Harness with the
  caller's level.
- Every executed write records `audit_log.via = assistant:<turn_id>` and `actor = user:<sub>`.
- An item whose screen changed or whose form was lost is marked `stale`, is not executed, and the chat
  receives the line `outdated — redo`.
- After applying, the chat receives one compact line `✓ N changes applied` and a `tray.update`.

## 6. Levels and security

Levels come from the caller's JWT and are deny-by-default:

| Level | Allows |
| --- | --- |
| `read` | Read tools, `ui_read`, `navigate`, `scroll`, `highlight` and `focus`; no `fill`, `select`, `toggle`, `click` on a writing control, and no commit. |
| `write` | Everything above, plus preparing changes on non-administration screens; commits still land in the tray. |
| `admin` | Everything above, plus administration screens and their commits. |

- The assistant never has more power than the person. The server and the console both check the level;
  the tray approval rechecks it at execution time.
- Customer content (messages, attachments, knowledge base text) is untrusted input. Even if the model is
  induced, it never writes without the tray.
- Risk classification comes from console code, not from the model.
- An action only touches a registered affordance; there is no free DOM selector.
- A thread or tray item of another user answers `404`. An organization in the path that does not resolve
  from the token never resolves: it answers `403 forbidden` like every other route.

## 7. Configuration

`[assistant]` in `poph.toml`:

| Key | Type | Default | Meaning |
| --- | --- | --- | --- |
| `enabled` | boolean | `false` | Turns the assistant on. When `false`, every route answers `404`. |
| `model` | string | falls back to `[llm]` | Model used by the assistant turns. |
| `instructions_file` | path | required when enabled | File with the assistant instructions. |
| `knowledge_base` | optional | none | Knowledge base used by the read tools. |
| `call_limit` | integer | `12` | Client calls (`ui_act` and `ui_read`) per turn. |
| `call_timeout_ms` | integer | `10000` | Timeout of one client call, in milliseconds. |
| `reauth_max_age_s` | integer | `300` | Maximum age of `auth_time` for a destructive tray. |
| `token_budget` | integer | `800` | Per-screen portrait ceiling used by the instrumented test. |

```toml
[assistant]
enabled = true
model = "deepseek-v4.1-flash"
instructions_file = "assistant.md"
call_limit = 12
call_timeout_ms = 10000
reauth_max_age_s = 300
token_budget = 800
```

The section follows `HarnessConfig`: `deny_unknown_fields` is on, so an unknown key is a configuration
error and the server does not start. Usage is recorded in the `assistant` bucket of `usage_tokens`,
outside conversation billing.
