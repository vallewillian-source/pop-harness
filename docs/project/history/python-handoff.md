> **Retired and frozen (2026-11-24).** This document describes a bridge hosted by the predecessor's Python
> backend. That backend was removed from the monorepo on 2026-11-24, so the bridge no longer exists and
> this page is kept only as history; §10 of the document itself scheduled its removal for that moment.

# Handoff from Element to the Harness (transitional bridge)

This document describes the bridge that lets the chat app (Element) see conversations that exist only in POP
Harness. The bridge lives in the Python backend, which is already the address Element calls. It is
transitional: it goes away together with the Python backend (section 10).

Status: the bridge is implemented and was accepted in the development environment, with the five acceptance
scenarios in the app. In production there is no linked organisation. Turning on a real organisation depends on
authorisation and on prerequisites that are outside this document.

## 1. What it is and why it exists

- Element keeps calling the Python backend API, with the same address and the same session. Nothing changes in
  the app.
- For an organisation **with an active link**, three calls start consulting the Harness: the conversation
  detail, the customer history and the closing of the service. The new conversations of those organisations are
  born in the Harness.
- For an organisation **without a link** (or with the link off), nothing changes: Python answers as before and
  makes no call to the Harness.
- Why Python forwards, and not Element talking directly to the Harness: Element uses a single API base and a
  single session for hundreds of routes that stay in Python. The Harness has no user login. Talking directly
  would require two bases, two sessions and that login.
- The Harness organisation token is kept by Python, once per linked organisation. The user token never leaves
  Python.
- This bridge is transitional: it disappears when the Python backend is switched off (section 10).

## 2. When each path answers

| Request | Organisation without an active link | Organisation with an active link |
| --- | --- | --- |
| Conversation detail | Python. If it does not exist, 404. | Python, if the conversation exists there. If not, consults the Harness. |
| Customer history (`client_identifier`, without `cursor` and without `agent_id`) | Python only. | Python and Harness together. |
| History with `cursor` or with `agent_id` | Python only. | Python only (the Harness has neither a filter by agent nor a cursor in this list). |
| Close service | Python. If it does not exist, 404. | Python, if the conversation exists there. If not, acts on the Harness. |

Rules that apply to the three calls:

- **Active link** means: the organisation row exists, `enabled` is true and the token variable exists in the
  process with a value. Any other situation is treated as an organisation without a link.
- The organisation used in the Harness **always** comes from the link row of the organisation of whoever asked.
  It never comes from the request.
- Ids in the Python format (starting with `cnv_`) are not sent to the Harness. Python answers 404 directly.

## 3. The three calls, in the exact order

### 3.1 Detail: `GET /v1/conversations/{id}`

1. Checks the conversation read permission.
2. Looks for the conversation in Python, in the organisation of whoever asked. If it finds it, answers and stops
   here.
3. Not found: if the id does not have the UUID format, answers 404 without consulting anything.
4. Reads the organisation link. Without an active link, answers 404.
5. Consults the Harness: `GET …/conversations/{id}`. Repeats once on a network or timeout failure.
6. Harness response:
   - 200: converts (section 4) and answers with `engine = "harness"`;
   - 404: answers 404 `NOT_FOUND`;
   - any other failure: answers 503 `HARNESS_UNAVAILABLE`.

### 3.2 Customer history: `GET /v1/conversations?client_identifier=…`

1. Checks the conversation read permission.
2. Only goes down the Harness path when there is a `client_identifier`, without `cursor` and without `agent_id`.
   Reads the link. Without an active link, answers with Python only.
3. With an active link, does **in parallel**:
   - the query in Python, with the same filters and `limit + 1`;
   - the queries in the Harness, with `external_peer` (the customer identifier, without leading or trailing
     spaces), `sort=recent` and `limit + 1`. Situation: without a filter, one query; `open`, two (`open` and
     `transferred`); `closed`, one. The channel does not go to the Harness: it is filtered afterwards, over the
     result.
4. Joins the two origins, converts the Harness ones (section 4), sorts by most recent activity (last message; if
   there is none, the creation date), with a tie-break by descending id, and cuts at `limit`.
5. `meta.pagination.has_more` stays true when the joined total exceeds `limit`, or when any query to the Harness
   brought more than `limit`. `next_cursor` always comes out null.
6. If the Harness fails, the response brings only the Python conversations and
   `meta.harness_unavailable = true`. It is not an error.

Each item in the list brings `engine`: `"python"` or `"harness"`.

### 3.3 Close: `POST /v1/conversations/{id}/close`

1. Checks the conversation write permission.
2. Looks for the conversation in Python. If it finds it, closes it in Python as before. Records `close`, or
   `close_noop` if it was already closed.
3. Not found: if the id is not a UUID, or if the organisation has no active link, answers 404.
4. Reads the conversation in the Harness (`GET`) to learn the situation and the version.
   - Already `closed`: sends no closing at all. Answers 200 with the conversation and records `close_noop`.
5. Sends `POST …/close` with the `If-Match` header equal to the version read. This POST is **not** retried on its
   own.
   - 200: answers with `status = "closed"` and records `close`.
   - 412 (the version changed between the read and the send): reads again and sends the closing **a single
     time**. If it returns 412 again, answers 409 `CONFLICT`.
   - 409 (already closed): reads again and answers 200 with the closed conversation. Records `close_noop`.
   - 404: answers 404 `NOT_FOUND`. Records nothing.
   - any other failure: answers 503 `HARNESS_UNAVAILABLE`. **Nothing is recorded as closed.**

## 4. Translation from the Harness to the Python format

The conversion is a pure function. It delivers the same format that the Python route already delivers to
Element, plus `engine`.

| Harness field | Field delivered to Element | Rule |
| --- | --- | --- |
| `id` | `id` | equal |
| `agent_id` | `agent_id` | text or `null` |
| `agent_name` | `agent_name` | text or `null` |
| `client_name` | `client_display_name` | empty becomes `null` |
| `external_peer` | `customer_external_id` | empty becomes `null` |
| `channel` | `channel` | required; empty is a format error |
| `status` | `status` | `open` → `open`; `transferred` → `open`; `closed` → `closed` |
| `created_at` (ms) | `first_message_at` | ISO UTC with `Z`, the same as Python's |
| `last_message_at` (ms) | `last_message_at` | ISO UTC with `Z`; `null` if there is none |
| `summary` | `summary` | empty becomes `null` |
| `matrix_room_id` | `matrix_room_id` | only comes with the room `ready` (see the rule in the Harness) |
| — | `engine` | `"harness"` |

Always out as `null`, because they exist only in Python: `client_id`, `client_matrix_ghost_user_id`,
`client_matrix_avatar_mxc_uri`, `avatar_url` and `whatsapp_instance_name`. In the format check, no screen
appeared that shows `avatar_url` or `whatsapp_instance_name` coming from the Harness. The Matrix customer fields
(`client_matrix_*`) were not checked screen by screen: if a screen starts using them, this table has to be
reviewed.

If the Harness response does not have the expected shape (missing required field, unknown status, empty channel,
date that is not a number), the conversion fails and the route answers 503. The body of the Harness response is
never forwarded to Element.

## 5. Organisation link

### 5.1 Table `v1_org_engine_links` (migration 189)

| Column | What it is |
| --- | --- |
| `org_id` | Python organisation (key; deleting the organisation deletes the link) |
| `engine` | origin of the link; only `harness` today |
| `harness_org_id` | corresponding organisation in the Harness |
| `base_url` | Harness address (origin, without a path) |
| `token_env` | **name** of the environment variable with the token. The value never goes to the database |
| `enabled` | switch. Starts off |
| `created_at`, `updated_at` | dates of the row |

The database refuses a `token_env` that does not look like a variable name (uppercase letters, digits and `_`),
refuses an `engine` different from `harness` and refuses empty fields. That way a token value cannot enter the
database by mistake.

The migration runs with `scripts/run_migrations.py` of the backend. It does **not** run on its own when the
backend starts.

### 5.2 Organisation token

- Each linked organisation has a Harness organisation token. It only operates that organisation.
- The value stays only in the environment of the Python process, in a variable whose name is in `token_env`.
- It goes to no database, versioned file, log, response or error message.
- Python reads the value on every call, in the authorisation header. Changing the value requires restarting the
  process. When the environment comes from a variables file used at container creation, the container has to be
  recreated.
- Creating the token in the Harness: through the Harness offline command line, with `token create` and the
  organisation. The value appears once, so it has to be written down at the same moment, straight into the
  environment file with restricted permission. Do not pass the value as a command argument and do not leave it
  in the shell history.

### 5.3 Creating, turning on and turning off an organisation

Create the row **turned off** first. Use parameters of the database client; the `<…>` markers are only for
reading.

```sql
-- 1. Create (off). Running it again neither turns it on nor off: the ON CONFLICT does not touch enabled.
INSERT INTO v1_org_engine_links (org_id, engine, harness_org_id, base_url, token_env, enabled)
VALUES ('<org_id>', 'harness', '<harness_org_id>', '<base_url>', '<NOME_DA_VARIAVEL>', false)
ON CONFLICT (org_id) DO UPDATE SET
  engine         = EXCLUDED.engine,
  harness_org_id = EXCLUDED.harness_org_id,
  base_url       = EXCLUDED.base_url,
  token_env      = EXCLUDED.token_env,
  updated_at     = NOW();

-- 2. Check (there is no token in the database; only the variable name).
SELECT org_id, harness_org_id, base_url, token_env, enabled
FROM v1_org_engine_links WHERE org_id = '<org_id>';

-- 3. Turn on.
UPDATE v1_org_engine_links SET enabled = true, updated_at = NOW() WHERE org_id = '<org_id>';

-- 4. Turn off (undoes the forwarding for that organisation).
UPDATE v1_org_engine_links SET enabled = false, updated_at = NOW() WHERE org_id = '<org_id>';
```

Careful: running step 1 again **swaps** `base_url`, `token_env` and `harness_org_id` of the existing row, and
that takes effect immediately. Check the row before running it again.

Before turning it on, also check that the variable named in `token_env` exists in the process with a value.
Check for its presence, without printing the value.

### 5.4 Effect of turning it on and off

- It applies on the next query, without restarting the process. There is no cache of the link. Tested with the
  alternation off → on → off in the same process.
- Without a row, with `enabled = false`, or with the variable missing or empty: the organisation stays 100%
  Python.
- A missing variable produces a warning in the log (`link_harness_unavailable`). Without a row or turned
  off, the log is debug only.
- The link checks that the variable **exists**, not that the token is **valid**. A wrong token appears as 503
  and, in the records, as `harness_refused_token`.

## 6. Errors and what the attendant sees

| Situation in the Harness | Detail | History | Close |
| --- | --- | --- | --- |
| 200 | conversation, `engine = harness` | item of the list | 200, `closed` |
| 404 | 404 `NOT_FOUND` | does not appear | 404 `NOT_FOUND` |
| 409 on the closing (already closed) | — | — | 200 with the closed conversation (`close_noop`) |
| 412 on the closing (version changed) | — | — | reads again and tries once; if it fails again, 409 `CONFLICT` |
| 401 or 403 (token refused) | 503 `HARNESS_UNAVAILABLE` | `meta.harness_unavailable` | 503 `HARNESS_UNAVAILABLE` |
| 400, 422 or another 4xx | 503 `HARNESS_UNAVAILABLE` | `meta.harness_unavailable` | 503 `HARNESS_UNAVAILABLE` |
| 5xx, network or timeout | 503 `HARNESS_UNAVAILABLE` | `meta.harness_unavailable` | 503 `HARNESS_UNAVAILABLE` |
| Response outside the expected shape | 503 `HARNESS_UNAVAILABLE` | `meta.harness_unavailable` | 503 `HARNESS_UNAVAILABLE` |

Safety rules of the closing:

- On any 503, nothing is recorded as closed in Python. The audit is only written when the Harness confirms.
- A 404 from the Harness is not treated as a failure: it means "the conversation is not there".
- A 503 does not mean that the conversation does not exist. That is why Python does not answer 404 in that case.

Texts that Element shows: the 503 message and the 409 (`CONFLICT`) one are in English in the code. That shows on
the screen (see limits).

## 7. Observability

- **Log:** one line per Element call that reaches the Harness, with the message `harness_repasse`. It brings the
  route (`detail`, `list` or `close`), the result, the duration in milliseconds, the `request_id`, the Python
  organisation and the Harness one.
- **Possible results:** `success`, `not_found`, `conflict`, `already_closed`, `refused`, `unavailable` and
  `error_internal` (an exception outside what was foreseen, which does not count as Harness unavailability).
- **Not in the log:** token, customer phone, customer name, message text, nor the Harness address.
- **No record** when there is no forwarding: organisation without a link, id in the Python format, list with
  `cursor` or with `agent_id`.
- **Counters:** `harness_repasse.<route>.<result>` and `harness_repasse.unavailable`, in the metrics registry
  that the backend already uses. No endpoint exposes those counters. They live in the memory of the process and
  reset on restart.
- **Python audit:** the closing writes `close` or `close_noop` in the `audit_event` record of the log, with the
  user who clicked. In the Harness, the author of the same action is the token.
- **httpx log:** the HTTP library logger stays at warning level, so as not to write the URL of the list (which
  carries the customer phone). That applies to the whole process, including other integrations that use that
  library.

## 8. Known limits

1. **Unified list without a cursor.** Element uses `limit = 20` and does not paginate that call. The maximum
   limit of Python is 100.
2. **The audit in the Harness records the token, not the person.** The attendant who clicked stays only in the
   Python log. Decision taken by the maintainer.
3. **Closing does not expel humans from the Matrix room.** On the Harness path, the room stays closed and the
   Matrix module warns in the room. If a human writes in it, nothing is sent to the customer. Decision taken by
   the maintainer.
4. **Latency.** Each authenticated call to the Harness takes about 370 to 500 ms, measured when opening the
   detail and in the list. The probable cause is the token check in the Harness, done on every request. That was
   not confirmed in the Harness code. Opening a Harness conversation and building the history with customer
   become slower because of it.
5. **Python response time to the Harness: 5 s** (connection: 2 s). If the Harness cluster takes longer than that
   to answer, Python sees a timeout and answers 503. The conversation may exist.
6. **`agent_name` comes empty in the list** for Python conversations, as it already was before the forwarding.
   Only the detail brings the name. Harness conversations bring the name in the list.
7. **The history card shows date and situation**, not which origin each conversation came from. The origin stays
   only in the API response (`engine`). Observed in the acceptance in the app.
8. **Channel filter after the Harness.** Because the channel is filtered over the result, the page may come with
   fewer items than `limit` when the Harness brought conversations from another channel.
9. **Filter by situation `open` makes two queries to the Harness.** The time is the same because they run in
   parallel, but the load on the Harness doubles in that case.
10. **Customer identifier with leading or trailing spaces.** Python compares the exact text. The Harness compares
    without the spaces. It only diverges if the data was stored with a space, which the channel path does not do.
11. **Order by activity with slightly different keys.** In Python, the reference date is the last message, then
    the first message, then the creation. In the Harness, it is the last message, then the creation.
12. **Response lost on the closing.** If the Harness closes but the response is lost, Element receives 503 and
    nothing is recorded in Python. On the next attempt, the conversation already appears closed and the response
    is 200 with `close_noop`.
13. **Transferred appears as open.** A conversation `transferred` in the Harness is shown as `open`. Whoever
    answers does not see the difference on that screen.
14. **Organisation without a link that asks for a conversation that does not exist** makes one extra read of the
    link before the 404. The response is the same.
15. **Table missing.** If migration 189 has not been applied, the calls that consult the link answer internal
    error (500), according to what is in the code. That applies to the detail and the closing of a conversation
    that is not in Python, and to the history with `client_identifier`. It was not tested on a database without
    the table.
16. **The link checks presence, not validity.** A wrong token only appears on the first call, as 503.
17. **`base_url` is only validated as non-empty text.** The database does not check the format of the address.
18. **Changing the token requires restarting** the process (or recreating the container, when the environment
    comes from a file).
19. **`X-Request-ID`.** Python records the Element header as it arrived. It only forwards it to the Harness when
    the format is safe (letters, digits and `._:-`, up to 128 characters).
20. **Counters without an endpoint.** They can only be read from inside the process, and they reset on restart.
21. **No user login in the Harness.** Every action in the Harness belongs to the organisation token. Element
    keeps authenticating the user in Python.

## 9. How to reproduce the acceptance

The acceptance has two steps, both in the development environment. The scripts that run them are internal
material of the project and are not in this repository.

1. **Bring the environment up.** One script brings up the development Matrix server, the Harness with its own
   database, the Python backend with the migrations applied to a test base, the chat app pointing at the
   development server and a test link turned on. It ends with a call from Python to the Harness, which has to
   answer successfully. That proves the Python → Harness path.
2. **Run the five scenarios in the app:**
   - (1) open the room of a Harness conversation: the system sender shows the agent name;
   - (2) the customer history card lists the Harness conversation and the Python one of the same customer;
     clicking the Harness one opens the right room;
   - (3) "Encerrar atendimento" ("Close service") changes the header to closed, closes the conversation in the
     Harness and warns in the room; the customer's next message opens a new conversation and a new room;
   - (4) with the Harness stopped, the history shows only the Python ones and the error when closing appears with
     the unavailable message;
   - (5) with the link turned off, the history goes back to showing only the Python ones, without a restart.

Automated tests of the forwarding (in the Python backend, with a fake Harness and a test database): the files
`tests/test_harness_bridge_*.py` and `tests/test_dashboard_v1_*_harness.py`. The ones that use a database need
the variable `POP_ATENDE_TEST_DSN`.

## 10. When to remove everything

The bridge goes away together with the Python backend, when every organisation is in the Harness. Before that,
in order:

1. Turn off the link of every organisation (`enabled = false`).
2. Point the webhook of each WhatsApp instance back to Python, if the cut has already been made. That is a
   separate procedure.
3. Confirm that there is no active conversation that only Python needs to answer.
4. Remove the forwarding routes, the integration package with the Harness, the observability record of the
   forwarding and the corresponding tests.
5. Remove the `v1_org_engine_links` table through its own migration, after confirming that no active row is
   needed.
6. Remove this document and the reference in `docs/reference/channel-contract.md`.

While the Python backend exists, Element keeps calling Python and the bridge keeps applying.

## 11. Where the Harness rules that the bridge uses are

- `docs/reference/api.md`, section "Conversation data for Element (RP-01)": fields `client_name`, `agent_name` and
  `matrix_room_id`, and the rule of the `ready` room.
- `docs/reference/api.md`, section "Conversation listing: filters and order by activity (RP-02)": `external_peer`,
  `status`, `sort=recent` and the `400` of a cursor with ordering by activity.
- `docs/reference/api.md`, section "Closing a conversation (MX-06)": `If-Match`, the codes 412 and 409 and the `close`
  audit.
- `docs/concepts/cluster.md`: what happens to `/admin/v1/orgs/{org}/…` when the Harness runs in a cluster.
