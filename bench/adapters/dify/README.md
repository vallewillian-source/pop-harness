# Dify adapter for the benchmark

This directory runs one Dify application against the fixed benchmark endpoint and exports
the measurement records in the BENCH-02 schema, with `harness` = `dify`. Dify is self-hosted
in Docker rootless. The six store tools are created as one custom API tool provider from
`bench/mock-api/tools.json`, and the application uses Dify's Function Calling agent strategy,
which passes the tool definitions to the model in the native `tools` parameter.

The adapter exposes an interactive conversation session. `open_conversation(case, out_dir, run)`
opens the conversation and returns a handle, `send_message(handle, message)` sends one client
message and returns the assistant reply, and `close_conversation(handle)` writes the exports.
The simulated customer of `bench/customer/` is interactive: its second message is generated from
the first reply, so the driver sends each message inside the conversation instead of writing the
whole list before the run. The session keeps the `conversation_id` Dify returns from the first
reply and sends it on every later message, so each reply is produced in the context of the
messages before it. Each client message produces one assistant turn in `turns.jsonl`, and each
turn carries the client wall clock of its own `POST /chat-messages`.

The batch path is a particular case of the session: `run_case` and `run_case.py --messages`
open a conversation, send the messages in order and close it.

The whole adapter lives in this directory. It reads `bench/mock-api/` and `bench/cases/` and
the BENCH-02 schema in `bench/measure/`, and it writes nothing outside `.state/` and the
requested output directory.

## Versions

| Component | Version | Source |
|---|---|---|
| Dify | 1.13.3 | [release](https://github.com/langgenius/dify/releases/tag/1.13.3), [official compose](https://github.com/langgenius/dify/blob/1.13.3/docker/docker-compose.yaml) |
| `langgenius/dify-api` | 1.13.3 | [Docker Hub](https://hub.docker.com/r/langgenius/dify-api/tags?name=1.13.3) |
| `langgenius/dify-sandbox` | 0.2.14 | the compose of the 1.13.3 release |
| `langgenius/dify-plugin-daemon` | 0.5.3-local | the compose of the 1.13.3 release |
| `langgenius/openai_api_compatible` | 0.0.87 | [marketplace metadata](https://marketplace.dify.ai/api/v1/plugins/langgenius/openai_api_compatible/versions), [plugin source](https://github.com/langgenius/dify-official-plugins/tree/main/models/openai_api_compatible) |
| PostgreSQL | 15-alpine | official image |
| Redis | 6-alpine | official image |
| Python stub / mock API | 3.12-slim | official image |

The plugin package is pinned by its unique identifier, including the marketplace checksum:

```
langgenius/openai_api_compatible:0.0.87@f91aff12eb99ddf7a35c82403f25f086fd65391914c3f5d48ce6f702bc7274ef
```

The marketplace metadata declares `minimum_dify_version` 1.0.0 for 0.0.87, so 1.13.3 is
supported.

### Why Dify 1.13.3

1.13.3 is the newest Dify release whose official `docker/docker-compose.yaml` is a single
self-contained file. From 1.14.0 the compose was split into many `envs/` fragments, which
would make this adapter depend on a directory tree instead of one reviewable file. The
comparison is visible in the repository: the 1.13.3 compose has no `env_file` entries, and
the 1.14.2 compose has several. 1.13.3 contains the classic Function Calling agent runner
(`api/core/agent/fc_agent_runner.py`) and supports the 0.0.87 plugin.

## Stack and port map

The stack has its own Compose project, `bench07-dify`, with named volumes and no
`container_name`, so it cannot collide with another project on this machine.

| Service | Image | Host port | Container port | Purpose |
|---|---|---|---|---|
| `api` | `langgenius/dify-api:1.13.3` | 18802 | 5001 | console API and Service API |
| `worker` | `langgenius/dify-api:1.13.3` | — | — | Celery worker |
| `db` | `postgres:15-alpine` | 15432 | 5432 | Dify and plugin metadata |
| `redis` | `redis:6-alpine` | 16379 | 6379 | cache and Celery broker |
| `sandbox` | `langgenius/dify-sandbox:0.2.14` | 18804 | 8194 | code execution |
| `plugin_daemon` | `langgenius/dify-plugin-daemon:0.5.3-local` | 18806 | 5002 | plugin runtime |
| `mock-api` | `python:3.12-slim` | 18778 | 18778 | the six store tools, mounted read-only from `bench/mock-api` |
| `model_stub` | `python:3.12-slim` | — | 8080 | credential validation only, never measured |
| `init_permissions` | `busybox:1.36` | — | — | one-shot volume ownership fix |

Every published port is bound to `127.0.0.1`. No other host port is opened. These ports are
reserved by the task and are **not** touched: 5432, 6379, 8080, 8081, 8008, 8045, 8096 to
8107, 9000, 18491, 18777 (the other benchmark API instance), 18779 (the other instance) and
18790 (the other harness instance).

The suggested web port 18801, nginx port 18803 and SSRF proxy port 18805 are **not
published**. The measured surface is the Service API and the exported DSL, so the Next.js
web container, nginx and the SSRF proxy are not part of this stack; `VECTOR_STORE` is left
at the Dify default and no dataset is used, so no vector store runs either. The three ports
stay free for another use. Plugin debugging (5003) is not published either.

Idle memory of the whole stack is about 780 MiB on the reference machine; plugin installation
adds a temporary Python environment build.

## From zero

Requirements: Docker in rootless mode, `python3` (3.11 or newer), `curl` and `openssl`. The
model endpoint key must exist at `~/.secrets/opencode-go-bench` with mode 600. The file holds
only the key, and nothing prints it.

```bash
bash bench/adapters/dify/setup.sh
```

`setup.sh` does all of this:

1. Creates `.state/stack.env` on first run with random values for the Dify secret key, the
   database and Redis passwords, the plugin daemon key, the inner API key, the sandbox key
   and the local admin password. The file is mode 600 and the directory is git-ignored.
2. Starts the Compose project with `--wait`, so the database, Redis, API, sandbox, plugin
   daemon, mock API and stub are healthy before the next step.
3. Creates the admin account, logs in and installs the pinned plugin from the marketplace.
4. Creates the model credential for `deepseek-v4.1-flash` and points it at the fixed base URL.
5. Creates the custom API tool provider `mock-api` with the six tools generated from
   `bench/mock-api/tools.json`, then imports `app-dsl.yml` and writes the application Service
   API key to `.state/app-key`.

Then run a case:

```bash
python3 bench/adapters/dify/run_case.py --case faq-001 --harness dify --out /tmp/bench-07
```

The command writes `turns.jsonl`, `conversations.jsonl` and `sessions/faq-001.json` to the
output directory. The session file is the BENCH-02 session shape; the two JSONL files are
produced by the collector in `bench/measure/`, which is imported and not modified.

Without `--messages` the adapter sends only the case's `first_message`, one turn. To conduct
a multi-turn conversation, pass a JSON file with the client messages in order:

```bash
cat > /tmp/bench-07-messages.json <<'JSON'
["How many days do I have to exchange a product after it arrives?", "And what about the shipping cost?"]
JSON
python3 bench/adapters/dify/run_case.py --case faq-001 --harness dify \
  --messages /tmp/bench-07-messages.json --out /tmp/bench-07
```

The file must hold a non-empty list of non-empty strings, and its length cannot exceed the
case's `max_turns`. The adapter refuses a different `conversation_id` in the middle of the
conversation instead of silently starting another one.

### Interactive session

The simulated customer is interactive, so the measurement driver uses the session functions of
`bench_dify.py` instead of the batch list:

```python
import bench_dify

handle = bench_dify.open_conversation("faq-001", "/tmp/bench-07", run=1)
reply = bench_dify.send_message(handle, case["first_message"])
next_message = customer.next_message()
bench_dify.send_message(handle, next_message)
turns, conversation = bench_dify.close_conversation(handle)
```

- `open_conversation(case, out_dir, run=1)` takes a case record or its identifier, reads the
  Service API key from `.state/app-key` (or `app_key`), checks the mock API and returns a handle.
  It sends nothing and writes nothing; the handle starts with no `conversation_id`.
- `send_message(handle, message)` sends one non-empty client message, waits for
  `message_end`, measures that turn on the client clock and returns the assistant text. The first
  call opens the conversation with `conversation_id` empty; every later call sends the identifier
  of the first reply. A different identifier in the reply is an error, and the case `max_turns`
  is enforced before a message is sent.
- `close_conversation(handle)` writes `turns.jsonl`, `conversations.jsonl` and the session export
  and returns `(turns, conversation)`, so the driver passes the transcription to the judge without
  rereading the file. Closing twice returns the records written the first time; a conversation
  with no assistant turn is an error. A closed handle takes no more messages.

The client is free to call `send_message` in a loop with `Customer.next_message()`: the second
message only exists after the first reply, which is why the session is the measured path.

Useful checks:

```bash
curl -s http://127.0.0.1:18802/health
curl -s http://127.0.0.1:18778/health
docker compose -f bench/adapters/dify/docker-compose.yml --env-file bench/adapters/dify/.state/stack.env ps
```

The mock API is the one from BENCH-04, mounted read-only as
`../../mock-api:/srv/mock-api:ro`. It is not copied and not edited. The copy running here
listens on 18778 only, which is the port reserved for this adapter.

The service runs with `--call-log /state/calls.jsonl`. That directory is mounted from
`.state/mock-api/`, so the file is on the host at `.state/mock-api/calls.jsonl`. It is
truncated when the service starts and receives one JSON line per tool call with `ts`, `tool`,
`arguments` and `idempotency_key`; the path is git-ignored. This is the per-instance call log
the coordinator defined for the three harnesses. The adapter's `tool_calls` still comes from
Dify's stored agent thoughts, which already carry the arguments; the call log is the shared
source for verifying calls across platforms.

## Provider configuration

The provider is the official plugin `langgenius/openai_api_compatible`, addressed by Dify as
`langgenius/openai_api_compatible/openai_api_compatible`.

| Setting | Value |
|---|---|
| API Base URL | `https://opencode.ai/inference/go/openai/v1` |
| Model | `deepseek-v4.1-flash` |
| Completion mode | `chat` |
| Function Call Type | `tool_call` (Tool Call) |
| Stream function calling | `not_supported` |
| Temperature | `0` |
| Seed | not sent; the plugin has no seed parameter |

The model's feature list returned by Dify is `["multi-tool-call"]`, which is what the plugin
reports when `function_calling_type` is `tool_call`.

### Seed

**Dify does not accept a seed, and the adapter does not send one.** The benchmark asks for a
seed statement in the methodology. The 0.0.87 provider schema has no `seed` variable; the
only `seed` strings in the plugin are unrelated TTS fields (`seed-tts`). The exported
application contains `completion_params` with `temperature: 0`, the stop list and the session
header described below, and no seed. Temperature 0 is sent on every model call.

## Native function calling

The answer is yes for this Dify version and this plugin: Dify offers the six tools to the model
through the native function-calling path, not through a prompt. The evidence is:

1. **Version and strategy.** Dify 1.13.3, application mode `agent-chat` (Dify's Agent app),
   `agent_mode.enabled: true`, `agent_mode.strategy: function_call`. The published export
   `app-dsl.yml` shows this, and lists all six tools with `provider_type: api`.
2. **Official documentation.** [The Agent node page](https://docs.dify.ai/en/self-host/use-dify/nodes/agent)
   describes the Function Calling strategy as: "Uses the LLM's native function calling
   capabilities to directly pass tool definitions through the `tools` parameter. The LLM
   decides when and how to call tools using its built-in mechanism." The same page covers the
   Agent app strategy selector.
3. **Dify source.** `api/core/agent/fc_agent_runner.py` builds the tool prompt messages and
   calls `model_instance.invoke_llm(..., tools=prompt_messages_tools, ...)`. The OpenAI
   compatible plugin then serialises those tools into the OpenAI `tools` array; its
   `function_calling_type: tool_call` branch reads `message.tool_calls` from the response.
4. **Live run.** A measured turn produced the stored agent thoughts below, with the tool call
   and its observation, and the model returned the tool call instead of prose:

   ```
   tool: search_knowledge
   tool_input: {"search_knowledge": {"query": "How many days to exchange a product after delivery?"}}
   observation: {"search_knowledge": "{\"answer\": \"Exchanges are accepted within 7 days of delivery, as long as the product is unused.\", ...}"}
   ```

5. **Tools in the request.** Dify's own UI/export is the configuration of record: the app
   export contains six `tool_name` entries, and Dify's model features list is
   `multi-tool-call`. The `tools_offered` field of every exported turn is the same six names.

### Schema fidelity

The six tools are created from `bench/mock-api/tools.json`, so the operation ids, property
names, types, descriptions and required lists are the contract. Dify's OpenAPI importer
(`api/core/tools/utils/parser.py`) maps only the parameter type, description, default and
required flag. It ignores JSON Schema `enum` and `additionalProperties`. The one contract
field that is therefore not enforced by the Dify tool UI is `transfer_to_department.department`:
it arrives as a string parameter whose description still enumerates the four values, but Dify
does not offer a select list. This is a Dify capability limit, not a substitute prompt: no
tool was replaced and no HTTP node was added.

Dify also does not display `additionalProperties` in the tool schema. The model still receives
the parameter description and the six tools in the native `tools` array.

## BENCH-02 records

`send_message` sends one client message to `POST /v1/chat-messages` with
`response_mode: streaming`, reuses the first `conversation_id` the events return for all later
messages, and reads each stored assistant message afterwards (`GET /v1/messages`) for the final
text and the resolved agent thoughts. `close_conversation` writes the records. One assistant
reply is one record in `turns.jsonl`; user messages are not records, matching the BENCH-02
fixtures.

| Field | Source |
|---|---|
| `case_id`, `harness`, `run` | command line and the case |
| `turn` | 1, 2, ... ; one record per assistant reply, in conversation order |
| `role` | `assistant` |
| `text` | `answer` of the stored message |
| `wall_ms` | client wall clock of this turn: request start to `message_end` of its own `POST /chat-messages` |
| `internal_ms` | `null`; Dify reports only one latency and no phase split |
| `input_tokens`, `output_tokens` | `metadata.usage` of the closing `message_end` |
| `reasoning_tokens` | `0`; Dify exposes no reasoning counter |
| `cache_read_tokens` | `0`; Dify exposes no cache counter |
| `tools_offered` | the six tools enabled on the app, in contract order; Dify does not expose a per-request offered set, so the app-level set is used and not the calls of the turn |
| `tool_calls` | stored agent thoughts, each with `name`, parsed `args` and `ok` |
| `jev` | `null`; there is no gate layer |
| `model` | `deepseek-v4.1-flash` |
| `ts` | end of the turn, ISO-8601 UTC |

`ok` is false when the observation is missing, starts with `Tool invoke error`, or is a JSON
object with an `error` key. `conversations.jsonl` is produced by the BENCH-02 collector from
the turn records: totals, assistant word count, `reask_count` 0 (Dify does not expose re-asks)
and `judge` null. `total_wall_ms` of the conversation is the sum of the client `wall_ms` of its
turns.

What Dify does not expose, and what the schema therefore records as `null` or `0`, is not
invented: `internal_ms` and `jev` are `null`, and the reasoning and cache counters are `0`.
Dify's usage object carries prices and one `latency`, but no per-phase timings and no cache or
reasoning detail, so the turn keeps the client wall clock.

## The gateway session header

The benchmark endpoint rejects a chat request that has no `x-opencode-session` header
(`MissingSessionID`). Dify's model credential schema has no field for a request header, and
Dify validates a new credential by calling the model. The adapter therefore does two things,
both visible in `bench_dify.py`:

1. **Run time.** The plugin exposes an `extra_headers` model parameter (documented in its own
   parameter help with the example `{"x-opencode-session": "{{#sys.conversation_id#}}"}`). The
   application sets

   ```json
   {"x-opencode-session": "bench07-dify"}
   ```

   in `model.completion_params`. Dify's Agent app passes completion parameters to the model
   plugin as literals: unlike a workflow LLM node, it has no variable pool for
   `completion_params`, so the documented `{{#sys.conversation_id#}}` form arrives at the
   gateway as that literal string. The adapter therefore pins one session id for the
   application. This is a Dify limitation, recorded in the findings; it does not change the
   endpoint, the model or the measured tokens, and Dify does not expose cache-read counters.
2. **Setup time.** The credential is first validated against the local `model_stub` service
   (which answers a minimal OpenAI completion), and the stored credential is then pointed at
   the fixed base URL by rewriting the endpoint in Dify's `provider_model_credentials` row and
   clearing the credential cache. The stub is never part of a measured turn.

This is a platform workaround for a gateway requirement, not a substitute for a capability.
The final provider configuration is the fixed endpoint. The workaround is also listed in the
findings below so the report can treat it as a Dify limitation.

## Tests

```bash
python3 -m unittest discover -s bench/adapters/dify -v
```

The tests are standard-library `unittest` and run without Docker or network. They cover the
OpenAPI generation from the contract, SSE parsing, thought merging, tool-call and error
handling, BENCH-02 record validation and totals, the interactive session (a handle with no
`conversation_id`, the second message sent with the identifier of the first reply, one assistant
record per client message, a per-turn `wall_ms`, the conversation total, the `max_turns` limit,
a closed handle and an empty conversation), the batch path over the same session, the published
DSL (six tools, Function Calling, temperature, no credential), the Compose port and image pins,
and the CLI contract.

## Findings for the benchmark report

- **Native function calling: yes.** Dify 1.13.3 with the official compatible plugin and the
  Agent app's Function Calling strategy passes the six tools through the native `tools`
  parameter. The platform can be compared on tool cases.
- **Tool schema fidelity is partial.** Dify's custom API tool importer drops JSON Schema
  `enum` and `additionalProperties`; `transfer_to_department.department` is a free string in
  Dify's tool UI while the contract has four allowed values. Names, types, descriptions and
  required lists match.
- **No seed.** Dify and the plugin expose no seed for this provider, so the runs are not
  seeded. Temperature 0 is sent.
- **Session header needs a workaround, and it is constant per application.** The gateway
  requires `x-opencode-session`; Dify can send it at run time through the plugin's
  `extra_headers` parameter, but credential validation cannot, hence the local stub and the
  stored endpoint rewrite in setup. Dify's Agent app does not resolve variables inside
  `completion_params`, so the adapter pins `bench07-dify` instead of a per-conversation id.
  A workflow LLM node would allow the plugin's documented
  `{{#sys.conversation_id#}}` form, but that is a different application type and is not the
  measured path here.
- **Missing counters.** Reasoning and cache-read tokens are not exposed, so they are `0`;
  `internal_ms` and `jev` are `null`.
- **Agent loop.** The app allows up to 8 agent iterations. A turn can contain several model
  calls (one tool round plus the answer), and the reported input and output tokens are the
  sum Dify records for the turn. The Dify agent system prompt is part of the input tokens.
- **No UI for evidence.** The stack does not run the web container; the app export is the
  published configuration and is what the evidence cites.
- **Multi-turn is native, and the session is interactive.** The Service API keeps the
  conversation with `conversation_id`: the first call opens it and every later call sends the
  identifier the application returned. `open_conversation`, `send_message` and
  `close_conversation` expose that as a session, so the driver can send the message the
  simulated customer produced from the previous reply; the batch `--messages` path is the same
  session with a fixed list. Each assistant reply is one turn, and Dify's stored messages for a
  conversation show every user message and every reply, which is the evidence that the second
  answer was produced in the context of the first.
- **The client clock is per turn.** Each `wall_ms` covers one `POST /chat-messages`, from the
  request to that turn's `message_end`, and the conversation `total_wall_ms` is their sum. The
  value of a later turn is not zero and does not include the turns before it.
- **`internal_ms` stays null.** Dify exposes no engine counter separate from the client wall
  clock, and the adapter does not invent one.

## Files

- `docker-compose.yml` — the stack, pinned images and the port map above.
- `setup.sh` — secrets, stack start and the call to `bench_dify.py configure`.
- `bench_dify.py` — console client, provider and tool setup, DSL import, chat run and records.
- `app-dsl.yml` — the application export (no credentials), including the six tools and the
  Function Calling strategy.
- `run_case.py` — the case CLI.
- `model_stub.py` — the credential validation stub; never measured.
- `test_*.py` — the standard-library tests.
