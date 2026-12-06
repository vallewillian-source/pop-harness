# Typebot adapter (BENCH-08, BENCH-17)

The Typebot side of the benchmark: a self-hosted Typebot stack, one published bot configured
with the fixed model endpoint and the six contract tools, and the export of one case in the
BENCH-02 measurement schema.

One invocation carries a whole conversation. Every client message is one
`POST /preview/startChat` call, and each call after the first sends the `sessionId` the
previous call returned, so the bot answers in the same chat. The wall clock is measured per
turn, around that turn's request, and the conversation total is the sum of those clocks.

Everything runs on remapped loopback ports and in its own Docker Compose project. It does not
touch any container, volume or port that already exists on the machine.

## Fixed model endpoint

| Setting | Value |
|---|---|
| Base URL | `https://opencode.ai/inference/go/openai/v1` |
| Model | `deepseek-v4.1-flash` |
| Temperature | `0` |

The base URL is stored in the OpenAI credential (`baseUrl`), and the model and temperature in
the bot's OpenAI block. The API key is read from `~/.secrets/opencode-go-bench` (or
`OPENCODE_GO_BENCH_KEY`) when `setup.sh` runs. It is written only into the encrypted
`Credentials` row; it is never in this directory, in the Compose file, in `bot.json`, in a log
or in the pull request.

## Versions and why

| Component | Pin | Source |
|---|---|---|
| Typebot builder | `baptistearno/typebot-builder:3.19.1` | Latest stable release when the task ran ([release v3.19.1](https://github.com/baptisteArno/typebot.io/releases/tag/v3.19.1), 2026-10-20) |
| Typebot viewer | `baptistearno/typebot-viewer:3.19.1` | Same release |
| Database | `postgres:16.16-alpine` | The official Compose file for v3.19.1 ([docker-compose.yml](https://github.com/baptisteArno/typebot.io/blob/v3.19.1/docker-compose.yml)) |
| Redis | `redis:7.4-alpine` | Same official Compose file (`redis:alpine`, pinned to the current 7.4 line) |
| Mock API host | `python:3.12.12-alpine` | Runs the unchanged `bench/mock-api/server.py` as the `bench-mock` service |

The task expected a MongoDB service. Typebot 3.19.1 does not use MongoDB: its official
Compose file starts `postgres:16` (as `typebot-db`) and `redis:alpine`, and the Prisma schema
is `packages/prisma/postgresql/schema.prisma`. This adapter follows the pinned release, so the
database is PostgreSQL 16.16 on the port the task reserved for it (`17017`), and Redis 7.4 is
added on `17018` because the pinned release requires it. The justification is the official
Compose file linked above.

Images are pinned by tag, not digest. The evidence below refers to the exact source tree of
`v3.19.1`.

## Port map

Every published port is bound to `127.0.0.1` and remapped away from the ports already in use.

| Service | Container port | Host port | Purpose |
|---|---|---|---|
| `typebot-builder` | `3000` | `18810` | Builder, REST API and preview chat API |
| `typebot-viewer` | `3000` | `18811` | Published bot viewer |
| `typebot-db` | `5432` | `17017` | PostgreSQL 16.16 |
| `typebot-redis` | `6379` | `17018` | Redis 7.4 |
| `bench-mock` | `18779` | `18779` | Mock business API (loopback only) |

The mock API of BENCH-04 runs as the `bench-mock` service on port `18779`, bound to
`127.0.0.1` on the host. In this rootless Docker network a container cannot reach a process
bound on the host, so the tools call `http://bench-mock:18779/tools/<name>` through the Compose
network; the host port exists for inspection only. The builder allows `bench-mock` through
`SSRF_ALLOWED_HOSTS`.

The service runs `bench/mock-api/server.py` unchanged with `--call-log /state/call-log.jsonl`;
the file is mounted from `.state/mock/call-log.jsonl`. Each received call adds one JSON line
with the tool, the arguments, the idempotency key and the instant. `run_case.py` reads this
shared log for the turn window, so the call source is the same for every harness.

Reserved ports that this stack does not use: `5432`, `6379`, `8080`, `8081`, `8008`, `8045`,
`8096` to `8107`, `9000`, `18491`, `18777`, `18778`, `18779`, `18790`.

## Native function calling: the answer with evidence

**Yes.** Typebot 3.19.1 declares the six contract tools natively as OpenAI function tools, for
the same model endpoint. The tool cases are comparable for this platform.

Evidence from the pinned source tree and from the export:

1. **Version and block.** The bot uses the `openai` block, action `Create chat completion`
   (`packages/forge/blocks/openai/src/actions/createChatCompletion.ts`). Its options come from
   `parseChatCompletionOptions`, which includes `tools` from `packages/ai/src/schemas.ts`.
2. **What the block accepts.** A tool is `{type: "function", name, description, parameters,
   code}`. Parameters are a flat list of typed entries: `string`, `number`, `boolean` or
   `enum` (with `values`), each with `description` and `required`. `parseTools.ts` converts
   them to a Zod object and `runChatCompletion.ts` passes them to the AI SDK `generateText`
   call as `tools`; the model receives standard OpenAI function declarations and may answer
   with `tool_calls`.
3. **Execution.** Each tool has a server-side JavaScript body. Typebot runs it in an isolated
   VM and returns its output to the model as the tool result, looping up to 6 model steps
   (`maxSteps` in `packages/ai/src/constants.ts`). The script documentation lists the
   limitations, including the server-side `fetch` that returns text
   ([Script block documentation](https://docs.typebot.com/editor/blocks/logic/script)).
4. **The official documentation.** The OpenAI block page has a "Tools" section: functions have
   a name, parameters and a JavaScript body that returns a value to the model
   ([OpenAI block documentation](https://docs.typebot.com/editor/blocks/integrations/openai)).
5. **The export.** `bot.json` is the export of the published bot. Its `openai` block contains
   six `type: "function"` entries named `search_knowledge`, `get_order`, `start_exchange`,
   `list_slots`, `book_slot` and `transfer_to_department`. Their names, descriptions,
   parameter names, types, required flags and enum values match `bench/mock-api/tools.json`.
   Each entry also has the `code` body that calls `http://bench-mock:18779/tools/...` with
   `fetch`; `parseTools` skips a tool without `code`, so the body is part of the declaration.

What the block does **not** support: JSON Schema keywords such as `additionalProperties`,
nested objects or arrays of objects. The six contract tools use only flat strings and one
enum, so nothing is lost here. `additionalProperties: false` from `tools.json` is not
representable and is not claimed; Typebot builds the object schema from the declared
properties and required flags.

In the sample run the model called `search_knowledge` and answered from its result, so the
native call path is exercised end to end, not just declared.

## The runtime shim: session header and temperature

The benchmark endpoint rejects a request without an `x-opencode-session` header
(`MissingSessionID`). Typebot's OpenAI credential has only `apiKey` and `baseUrl`
(`packages/forge/blocks/openai/src/auth.ts`), and the block has no option for a custom header.
This is the same transport problem the POP Harness adapter solves with a local relay.

Typebot also does not send temperature 0 natively: the block stores `temperature: 0`, but the
bundled AI SDK treats `deepseek-v4.1-flash` as a reasoning model and logs `The "temperature"
setting is not supported by this model - temperature is not supported for reasoning models`,
so the setting never reaches the provider. The benchmark protocol fixes temperature 0 for
every harness, and the shim sets it in the request body to keep that common setting; without
it Typebot would run at the provider default and the comparison would measure the platform
SDK instead of the harness.

The shim is a preload module, `bench-header.cjs`, mounted into the builder and loaded by
`builder-entrypoint.sh` (a copy of the image entrypoint that keeps `--no-node-snapshot` and
adds `--require /app/bench-header.cjs`). For requests to `https://opencode.ai/` it adds
`x-opencode-session: bench-08` and the user agent `bench08-typebot/1.0`, and it replaces
`temperature` with `0` in a JSON object body. It changes no URL, model, message list or tool
schema; the credential still names the fixed base URL. The header and the temperature are
required just to run the case, not a substitute for the endpoint or for function calling.

The shim is in `bench-header.cjs`, and the entrypoint copies are `builder-entrypoint.sh` and
`viewer-entrypoint.sh`. Both are mounted read-only by `docker-compose.yml`. `test_shim.py`
runs the module with a recording fetch and asserts the upstream body carries
`temperature: 0` with the model, messages and tools untouched, while a mock-API call is left
alone.

## Multi-turn conversation

Typebot 3.19.1 has no `POST /preview/continueChat` route: it answers `404`. The native way to
continue a chat is the `sessionId` field of `startChat` itself. The first call omits it and
the response carries a new one; every later call sends the id the previous response returned,
with the next client message:

```json
{
  "sessionId": "<sessionId of the previous response>",
  "message": {"type": "text", "text": "<client message>"},
  "isStreamEnabled": false,
  "textBubbleContentFormat": "markdown"
}
```

The adapter reads the `sessionId` of each response and always sends the most recent value, so
the bot keeps the context of the earlier messages. It follows the same rule for token usage:
after each turn it reads the `Prompt Tokens` and `Completion Tokens` variables from the
`ChatSession` row of the `sessionId` that turn returned.

`--messages` takes a JSON file with the list of client messages. Without it the adapter sends
the case `first_message`, which keeps the one-question cases working:

```bash
python3 run_case.py --case faq-001 --harness typebot \
  --messages /tmp/bench-17-messages.json --out /tmp/bench-17
```

Each client message produces one `assistant` record, in order, with no synthetic `user`
record, the same count the other adapters publish. The record carries the `wall_ms` of its own
`startChat` call, measured with `time.monotonic()` on the client. No record inherits the clock
of another turn, and the conversation `total_wall_ms` is the sum of those clocks;
`conversations.jsonl` therefore reports one turn per client message. `internal_ms` stays
`null`: Typebot exposes no engine counter. The client text lives in the simulated customer's
transcript (`Customer.save_transcript`), not in `turns.jsonl`.

Replacing the continuation with a prompt, an HTTP block or a webhook would change what the
benchmark measures. The native `sessionId` path is the only one the adapter uses; the absence
of a native function-calling feature on another platform is a benchmark finding, not something
this adapter works around.

## Interactive session

The simulated customer of `bench/customer/customer.py` builds each message from the agent's
previous reply, so the driver cannot know the whole list in advance. The adapter exposes the
conversation as a session that stays open between turns:

```python
handle = run_case.open_conversation(case, out_dir, run=run)
while not customer.finished:
    message = customer.next_message()
    reply = run_case.send_message(handle, message)
    customer.receive(reply)
turns, conversation = run_case.close_conversation(handle)
```

`case` may be the case mapping from `bench/cases` or the simulated customer's `Case` object;
the adapter reads only its identifier (`id` or `case_id`) for the export. `open_conversation`
reads the adapter state, starts `bench-mock` when it is not healthy and returns a handle; it
opens no request. `send_message` sends exactly one client message, waits
for the bot, measures that turn's client clock, keeps the `sessionId` the response returned for
the next call and returns the agent text. `close_conversation` writes `turns.jsonl` and
`conversations.jsonl` and returns `(turns, conversation)`, so the driver can pass the transcript
to the judge without reading the file again. The batch `--messages` is the short form: it walks
a prepared list through the same three functions.

## Seed

**Typebot does not accept a seed, and the adapter does not send one.** The
`Create chat completion` options are `model`, `messages`, `tools`, `temperature` and
`responseMapping` (`packages/ai/src/parseChatCompletionOptions.ts`); there is no seed field,
`runChatCompletion.ts` does not pass one to `generateText`, and `run_case.py` exposes
`SEED_SUPPORTED = False`. The methodology must record Typebot as a no-seed platform.

## What the platform does not expose

| Field | Typebot source |
|---|---|
| `wall_ms` | Client wall clock around that turn's preview chat request, including every tool round; measured per turn |
| `input_tokens`, `output_tokens` | The block's `Prompt tokens` and `Completion tokens` response mappings, read from the pinned `ChatSession` row after the turn |
| `reasoning_tokens`, `cache_read_tokens` | `0`; the block does not save them and the schema requires an integer |
| `internal_ms` | `null`; there is no separate internal timing |
| `jev` | `null`; Typebot has no gate layer |
| `tools_offered` | The six tools the bot enables for the model; the adapter records this bot-level set on every turn, not the tools called in the turn |
| `tool_calls` | Calls in the shared `bench-mock` call log inside the turn window |
| `model` | `deepseek-v4.1-flash` |
| `ts` | UTC instant of the request |

`tools_offered` follows the coordinator's definition: it is the set the platform makes
available to the model at the agent level (the six tools enabled in the bot), not the set that
was actually called. `tool_calls` is the observed subset. Typebot does not expose the offered
set per request, so the bot export is the source.

If the `ChatSession` read is unavailable, the token counters stay at `0` and both files are
still written. The mock calls come from the shared `--call-log` file for the turn window. The
shared log records received calls and not the response status, so `ok` is true when the call
reached the mock API; argument validation remains the server's, and an invalid call is logged
as received.

## Bootstrap, and why there is SQL here

Self-hosted Typebot has no CLI or REST route that creates the first user, an API token or an
encrypted credential. `setup.sh` therefore does the smallest local bootstrap against the
pinned schema:

1. `docker compose up -d` with the pinned images; waits for the builder (`/api/auth/csrf`) and
   PostgreSQL.
2. Seeds one local admin user (`bench08user`) and one bearer token (SHA-256 of a random value,
   written only to `.state/api-token`, mode `600`).
3. Encrypts the OpenAI credential exactly as `packages/credentials/src/encrypt.ts` does
   (AES-256-GCM, 12-byte IV, base64 ciphertext with the tag) inside the builder container, and
   inserts the `Credentials` row with the workspace id.
4. Uses the product's own REST API for everything after that: `POST /api/v1/workspaces`,
   `POST /api/v1/typebots/import`, `POST /api/v1/typebots/{id}/publish`,
   `GET /api/v1/typebots/{id}` (written back to `bot.json`) and
   `POST /api/v1/users/me/api-tokens`.

The credential id is fixed (`bench08openai`), so the published export is stable across a fresh
stack. The key is read from the environment, piped into the encryption step on stdin and
never printed or stored outside the `Credentials` row.

`run_case.py` uses the preview chat API (`POST /api/v1/typebots/{id}/preview/startChat`), the
same engine the viewer uses, and continues the chat with the `sessionId` each response returns.
It does not need a browser.

## Run from zero

Requirements: Docker in rootless mode with the Compose plugin, Python 3 with only the standard
library, and the model key in `~/.secrets/opencode-go-bench` (or `OPENCODE_GO_BENCH_KEY`).

```bash
cd bench/adapters/typebot
./setup.sh
python3 run_case.py --case faq-001 --harness typebot --out /tmp/bench-17
python3 -m unittest discover -s . -v
```

The bot is one group: a text input, an OpenAI block with the six tools, a reply block and a
loop back to the input. The conversation history is the `Dialogue` variable, alternating user
and assistant messages. The system message fixes the store role and the reference date
(5 December 2026, the same date as `bench/mock-api/data.json`).

## The run

A run with the two messages below produces two assistant records and one conversation
(timings and token counts vary per run):

```bash
python3 run_case.py --case faq-001 --harness typebot \
  --messages /tmp/bench-17-messages.json --out /tmp/bench-17
```

```text
run_case: faq-001 wrote 2 turn(s) and 1 conversation to /tmp/bench-17 (2 exchange(s), 6475 ms)
```

```json
{"case_id": "faq-001", "harness": "typebot", "run": 1, "turn": 1, "role": "assistant", "text": "You have **7 days** from delivery to request an exchange, as long as the product is unused.", "wall_ms": 2502, "internal_ms": null, "input_tokens": 2167, "output_tokens": 85, "reasoning_tokens": 0, "cache_read_tokens": 0, "tools_offered": ["search_knowledge", "get_order", "start_exchange", "list_slots", "book_slot", "transfer_to_department"], "tool_calls": [{"name": "search_knowledge", "args": {"query": "How many days do I have to exchange a product after it arrives?"}, "ok": true}], "jev": null, "model": "deepseek-v4.1-flash", "ts": "2026-12-06T00:26:19Z"}
{"case_id": "faq-001", "harness": "typebot", "run": 1, "turn": 2, "role": "assistant", "text": "The delivery policy I can see only covers timing (3–5 business days after confirmation) — it doesn't state shipping costs. Could you share your order number so I can check the delivery fee on it?", "wall_ms": 3973, "internal_ms": null, "input_tokens": 2141, "output_tokens": 305, "reasoning_tokens": 0, "cache_read_tokens": 0, "tools_offered": ["search_knowledge", "get_order", "start_exchange", "list_slots", "book_slot", "transfer_to_department"], "tool_calls": [{"name": "search_knowledge", "args": {"query": "shipping cost policy"}, "ok": true}], "jev": null, "model": "deepseek-v4.1-flash", "ts": "2026-12-06T00:26:22Z"}
```

The conversation has `turns` `2` and `total_wall_ms` `6475`, the sum of the two client clocks.
The first call
returned a `sessionId`; the second call sent that exact value and returned a new one, which a
third message would send. The first case message is answered with the `7 days` and `unused`
facts from the mock knowledge base, through one native `search_knowledge` call.

The same run with a follow-up that depends on the first answer, `Does that period include
weekends?`, answered `The policy states exchanges are accepted within 7 days of delivery. It
doesn't exclude weekends or holidays, so those days count too.`, which is the context of the
first message carried into the second turn.

## Tests

```bash
python3 -m unittest discover -s bench/adapters/typebot -v
```

The tests use only the standard library plus the Node runtime that the stack already needs
for the shim proof. They check the pinned Compose versions and port map, the six tool
declarations against `bench/mock-api/tools.json`, the shared call log mapping, the session
header and the forced temperature in the outgoing body, the absence of a key or seed in the
bot export, and that the exported records pass `bench/measure/schema.py`.
