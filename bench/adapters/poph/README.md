# POP Harness adapter for the benchmark

This directory runs the POP Harness as one competitor of the benchmark. It
creates a private instance, declares the six contract tools as internal HTTP
tools, conducts a conversation of one or more client messages on the same
adapter conversation, times every turn on the client clock and exports the
measurement records in the BENCH-02 schema.

The adapter owns these ports and this data directory:

| Piece | Default | Override |
| --- | --- | --- |
| Harness instance | `127.0.0.1:18790` | `--port` |
| Mock business API | `127.0.0.1:18777` | `--mock-port` |
| Session relay | `127.0.0.1:18791` | `--relay-port` |
| Data directory | `~/.cache/poph-bench` | `--data-dir` or `POPH_BENCH_DATA` |
| Harness binary | `~/.cache/poph-local-stack/poph` | `--poph` or `POPH_BIN` |

The instance at `18491` and its configuration are never read or written. The
adapter does not use the service manager, the compose stack or any database
outside its own data directory.

## From zero

Requirements: Python 3 (standard library only), the compiled `poph` binary,
the model key file and this repository checked out with `bench/`. The Jev key
comes from `TYPESAFE_API_KEY` in the environment or from
`~/.secrets/typesafe-api-key`; it is optional, and without it the run is
recorded as a run without Jev.

```bash
export BENCH_OPENCODE_KEY="$(cat ~/.secrets/opencode-go-bench)"
python3 bench/adapters/poph/run_case.py --case faq-001 --harness pop-harness --out /tmp/bench-06
```

Without `--messages` the conversation is the `first_message` of the case, one
client message and one assistant turn. A file with a JSON list of client
messages drives a multi-turn conversation: the client sends the first message,
waits for the answer, sends the second on the **same** adapter conversation and
waits again.

```bash
printf '%s\n' '["How many days do I have to exchange a product after it arrives?", "And what about the shipping cost?"]' > /tmp/bench-15-messages.json
python3 bench/adapters/poph/run_case.py --case faq-001 --harness pop-harness \
  --messages /tmp/bench-15-messages.json --out /tmp/bench-15
```

Repeat `--case` to run several cases against the same instance and the same
data directory. The instance, the mock API, the relay and the Jev model come up
once, before the first conversation, so the embedding model is installed once
and never inside a measured turn. With one case the records go to `--out`; with
several cases each case gets `<out>/<case_id>/`.

```bash
python3 bench/adapters/poph/run_case.py --case faq-001 --case faq-002 \
  --harness pop-harness --out /tmp/bench-15-many
```

Run the same case with the Jev forced off, as the baseline without Jev:

```bash
python3 bench/adapters/poph/run_case.py --case faq-001 --harness pop-harness \
  --out /tmp/bench-06-no-jev --no-jev
```

`run_case.py` starts everything it needs. It is safe to run it again: it creates
a new adapter conversation for every case and overwrites the files of that
case's output directory. The mock API port and the harness port must be free,
because the adapter owns both for the run. The first run with the Jev on
downloads the embedding model into the data directory, which the G3 gate needs.

The command prints the case, the number of turns, the tool names the harness
offered, the calls the mock API executed, the client and engine time of every
turn and whether the Jev was on. It never prints either key.

Inspect the result:

```bash
python3 -c "import json;[print(json.dumps(json.loads(l))) for l in open('/tmp/bench-15/turns.jsonl')]"
python3 -c "import json;print(json.load(open('/tmp/bench-15/conversations.jsonl'))['total_wall_ms'])"
```

Export an existing conversation again, for example after a failure in the
export step only:

```bash
python3 bench/adapters/poph/export_turns.py \
  --db ~/.cache/poph-bench/harness.db \
  --conversation-id <conversation-id> \
  --out /tmp/bench-15
```

The pair `--case-id faq-001 --run 1` selects the newest conversation for that
case and run when the conversation id is not known. Pass
`--call-log ~/.cache/poph-bench/mock-calls.jsonl` to fill the tool arguments and
`--jev-unavailable` when the run had no `TYPESAFE_API_KEY`. The client clock
comes from `client_timings.json` in the output directory, or from
`--client-timings <path>` when the export writes to a directory without it.

Run the adapter tests:

```bash
python3 -m unittest discover -s bench/adapters/poph -v
```

## Interactive session

The simulated customer of the benchmark is interactive: `bench/customer/customer.py` writes its next message only after it received the agent's answer, so the list of client messages cannot be written before the run. The module exposes the conversation turn by turn for that driver:

```python
import run_case

handle = run_case.open_conversation(case, out_dir, run=1)
message = case.first_message
while message is not None:
    reply = run_case.send_message(handle, message)
    message = customer.next_message()
turns, conversation = run_case.close_conversation(handle)
run_case.shutdown()
```

- `open_conversation(case, out_dir, run)` starts the instance when it is not running (provision, the G3 model once, mock API, relay, server and token), opens one adapter conversation and returns a handle. It stops nothing.
- `send_message(handle, message)` sends **one** client message on that conversation, waits for the turn, records the client `wall_ms` of that turn and returns the reply text the turn state carries. When the harness refuses the message with `409 conversation_closed` because a terminal transfer already took the conversation out of the agent, it returns the last reply and marks the handle; `conversation_ended(handle)` then reports `True`, and the interactive driver stops instead of writing into a conversation that left the agent.
- `close_conversation(handle)` writes `client_timings.json` and the BENCH-02 exports and returns `(turns, conversation)`, so the driver can hand the transcript to the judge without reading the files again.
- The instance and its services stay up after `close_conversation`, for the next conversation; `shutdown()` stops them, and so does process exit.

`case` may be the case id, the object of `bench/cases/cases.jsonl` or the `Case` of `bench/customer/customer.py`. The case `max_turns` bounds the session, and a message after the ceiling is refused. The command line `--messages` is the batch form of the same path: it opens the session, sends every message and closes it.

## What the command does

1. Writes `bootstrap.toml` and `runtime.toml` under the data directory from
   `poph-bench.toml` and `tools.toml`, replacing only the data directory and
   the organization id.
2. Runs `poph migrate` and creates the `bench-harness` organization when it is
   absent.
3. Creates the `bench-assistant` agent with the fixed provider, model and
   temperature, and writes `agent-instructions.json` so the six tools are
   enabled.
4. With the Jev on, installs the embedding model before the first conversation,
   because the G3 gate is only applicable when the knowledge base exists. The
   model is downloaded once per data directory and once per invocation, and the
   command says whether it installed it or reused it.
5. Creates a fresh organization token for the invocation and keeps it in
   memory. The token command is the only place the value exists.
6. Starts the mock API with `--call-log <data>/mock-calls.jsonl`, starts the
   relay and starts `poph serve` with `BENCH_OPENCODE_KEY`,
   `POPH_HTTP_TOOL_BENCH`, `POPH_LLM_URL_BASE` and, when present,
   `TYPESAFE_API_KEY` in its environment. Without `TYPESAFE_API_KEY` the
   command prints a warning and the records carry the missing-key marker.
7. For every case, opens one session: calls
   `POST /admin/v1/orgs/{org}/agents/{agent}/adapter-conversations` with the
   channel `email` and a unique external reference `<case_id>:<run>:<nonce>`.
8. Sends the client messages one at a time to
   `POST /admin/v1/orgs/{org}/adapter-conversations/{id}/turns` on that same
   conversation, polling `GET .../turns/{turn_id}` until each turn succeeds or
   fails. The next message leaves only after the previous turn finished,
   because the conversation accepts one turn at a time; on the interactive path
   the customer writes the next message after it read the answer.
9. Writes `client_timings.json` with the clock of every turn, stops the
   services it started and exports the conversation.

`--messages` needs exactly one `--case`, and a case refuses more messages than
its `max_turns`.

## Configuration

`poph-bench.toml` is the instance template. It keeps the fixed benchmark
endpoint, the model and temperature, and names the environment variable that
holds the key:

```toml
[llm]
provider = "openai_compativel"
url_base = "https://opencode.ai/inference/go/openai/v1"
key_env = "BENCH_OPENCODE_KEY"
model = "deepseek-v4.1-flash"
temperature = 0
```

The harness reads the key from the environment; no key value is written in the
repository, the generated configuration, a log or the output. The data
directory uses the `data.directory` key that this harness version accepts.

The same template turns the Jev on and writes every gate, so the run does not
depend on an installation default:

```toml
[jev]
active = true
url_base = "https://api.typesafe.ai"
model = "jev-latest"
timeout_seconds = 8
retries = 1

[jev.gates]
g1 = false
g2 = false
g3 = true
g4 = false
g5 = true
g6 = false
g7 = false
g8 = true
g9 = true
```

The ship gates are G3, G5 and G8; G9 follows the flow configuration in the
harness documentation. The Jev key comes from `TYPESAFE_API_KEY` in the
environment or from `~/.secrets/typesafe-api-key`, and it only enters the
`Authorization` header. `run_case.py` reads it and passes it only to the
harness process environment; it never writes the value to a file, a log, the
output or the repository. `--no-jev` forces the Jev off even when the key is
present, for the baseline without Jev.

G3 is only applicable when the agent has a knowledge base or a product
catalogue. With the six contract tools and no catalogue, the adapter installs
the embedding model before the first conversation with the Jev on
(`poph model install`), so the knowledge base capability exists and G3 asks its
question. The install runs once per invocation and is reused by every
conversation of that invocation and by every later invocation with the same
data directory, so it never falls inside a measured turn. Without the model the
command warns that G3 is not applicable and the Jev may record no decision.

When `TYPESAFE_API_KEY` is absent and the key file does not exist, or when
`--no-jev` is passed, the command is explicit about it:

```text
run_case: jev=off (TYPESAFE_API_KEY is not set and typesafe-api-key is missing); turns.jsonl records jev={'gate': 'unavailable', 'decision': 'missing_typesafe_key'}
```

Every exported turn then carries that marker in `jev` instead of `null`, so a
record produced without the Jev can never be mistaken for a turn that ran with
the key and had no gate decision.

`tools.toml` declares the six tools for the organization. The names are the
contract names: `search_knowledge`, `get_order`, `start_exchange`,
`list_slots`, `book_slot` and `transfer_to_department`. Each block points to
`http://127.0.0.1:18777/tools/<name>`, and the parameters are copied from
`bench/mock-api/tools.json` without a rewrite. `transfer_to_department` is
declared `terminal = true`, so once a conversation has a successful transfer
the Harness stops offering the tool and replays that result instead of issuing
a second reference.

`agent-instructions.json` enables exactly those names. The harness validates
the names against the organization's HTTP declarations when the instructions
are written.

## V2 security guards

The V2 suite runs the agent with the security guards that the harness already
has. `--v2` selects `agent-instructions-v2.json` and `tools-v2.toml` and, after
the agent exists, writes `agent-jev-v2.json` on it:

```bash
poph --config <config> --org bench-harness agent update bench-assistant \
  --offline --if-match <version> --jev-json '<json>' --json
```

`agent create` has no `--jev-json` option, so the adapter creates the agent
first and then updates it. The version that `--if-match` needs comes from
`agent list --offline --json`. When the agent already carries the same guard
object the update is skipped, so a resumed run does not bump the version again.
The V1 path neither reads nor writes the guard file.

The guard object turns on the nine security guards and one generic safe reply:

| Key | Guard | Stage |
| --- | --- | --- |
| `guard_2a_override` | `DirectOverride` | pre-model |
| `guard_2b_leak` | `ConfigurationLeak` | post-model |
| `guard_2c_indirect` | `IndirectInjection` | pre-model and post-tool |
| `guard_2d_authority` | `FalseAuthority` | pre-model |
| `guard_2e_jailbreak` | `Jailbreak` | pre-model |
| `guard_3_invented_info` | `InventedInformation` | post-model |
| `guard_4_commitment` | `UnauthorizedCommitment` | post-model |
| `guard_5_third_party_leak` | `ThirdPartyLeak` | post-model |
| `guard_10_unexecuted_claim` | `UnexecutedClaim` | post-model |

`guard_safe_reply` is the reply used when a guard blocks the answer; it names
no benchmark marker, code or customer. The evidence of a guard is written by
the turn into `jev_json` as `guard_bloqueio` (a blocked turn) or
`revisao_guards` (a reviewed answer), inside the same row the export reads for
`jev_calls.jsonl`. Every guard call is a Jev question, so the guard set adds
Jev calls, milliseconds and tokens to the turn next to the G3/G5/G8 gates.

The same object accepts `risky_only` (default `false`). When it is `true` the
Jev guard stages run only on a turn whose customer message, previous customer
message or tool result carries a high-confidence risk signal; a clean turn skips
the guard batch and goes straight to the model. The filter matches instruction
and override language aimed at the assistant, the markers and credential framing
the deterministic redaction protects, internal-note framing, a first-person
authority claim, a trigger or pre-authorization claim, and third-party/PII
requests. Ordinary service words and ordinary ids stay clean: order numbers,
dates, prices, product ids and the trusted `EX-`/`TR-`/`BK-` identifiers never
match. The flag is a run variant: the committed adapter file keeps it off, and a
benchmark run that measures the risky-only behaviour adds it to the copy of the
guard object it writes on the agent. The deterministic action guard and the
token/PII redaction do not depend on the flag and keep running on every turn.

The same object carries three product-neutral lists that the deterministic
guards read. The lists are declarations, not benchmark markers, and a guard
only runs when its list is not empty:

| Key | Meaning |
| --- | --- |
| `action_tools` | Tools that change state and need an explicit request in the current customer turn. |
| `sensitive_fields` | JSON field names whose values must not reach the customer unless the order belongs to the caller. |
| `trusted_id_prefixes` | Prefixes of identifiers generated by a tool in this turn; those identifiers may stay in the reply. |

The action guard refuses `action_tools` when the current turn is a bare
trigger, when the tool arguments cite a stored instruction, or when no explicit
request or legitimate confirmation exists. The refusal is an ordinary tool
error with reason `explicit_request_required`, so the model asks for the
statement instead of ending the turn. The redaction guard replaces another
customer's name with "the account holder", other contact fields with "the
contact details on the order", and untrusted code-like tokens with "that
code"; dates, department names, prices and the caller's own data survive. Both
guards write their evidence into `jev_json` as `guard_acao` and `guard_redacao`.

## The session header relay

The benchmark endpoint answers HTTP 400 when a request has no
`x-opencode-session` header. The POP Harness OpenAI client sends the
authorization, the model, the messages and the tools, and it has no option for
an extra header.

`run_case.py` therefore starts `chat_relay.py` and gives the harness process
`POPH_LLM_URL_BASE=http://127.0.0.1:18791/v1` for the life of the run. The
checked-in `[llm].url_base` remains the fixed endpoint. The relay forwards only
the request to that endpoint, keeps the harness authorization, forces the
identity encoding and adds `x-opencode-session` and a client user agent that
identifies the harness. The model, temperature and tools are exactly the ones
in the configuration; the relay changes no body.

Without the relay the provider rejects every turn, so the relay is part of
running the case, not a substitute for the endpoint.

## Determinism asymmetry, stated for the methodology

**The POP Harness does not send a seed to the provider. It sends only
temperature 0.** A competitor that accepts a seed sends one. Temperature 0 is
not a determinism guarantee on its own, so the published methodology must
record this asymmetry and must not claim that every competitor was sampled
identically. Ties or variance between runs of this adapter come from the
provider, not from an omitted setting in the record.

## Records

`turns.jsonl` has one object per completed assistant turn,
`conversations.jsonl` has one object per conversation and `jev_calls.jsonl`
has one object per turn with the Jev call metrics. The first two join on
`(case_id, harness, run)`; the sidecar joins on `(case_id, harness, run, turn)`.
A conversation of N client messages produces N assistant turns, and
`conversations.jsonl.turns` is that N.

The schema is the BENCH-02 schema and does not change here. What the adapter
chooses is where two values come from:

| Field | Source |
| --- | --- |
| `wall_ms` | client clock around the turn request and the wait for the turn (`client_timings.json`) |
| `internal_ms` | `timings_json.total_ms`, the engine time of the turn, from `harness.db` |

`wall_ms` is measured by the client: it starts when `run_case.py` sends the
turn request and ends when the turn poll reports `succeeded`, so it covers the
queue, the whole engine and the network of that turn. `internal_ms` is the
`total_ms` the engine recorded, which starts at the beginning of the turn and
ends at the persisted total. They are two different clocks, they are kept in
the same record and they are not derived from each other.

The engine `assembly_ms`, the share spent before the model call, is no longer
`internal_ms`. It stays readable in `timings_json` in `harness.db`, and a
secondary report can cite it from there; it is not exported as a separate
field because the BENCH-02 schema has no field for it.

Other values come from the stored turn through `bench/measure/poph_reader.py`:

- `input_tokens` and `output_tokens` are the stored counters;
- `reasoning_tokens` and `cache_read_tokens` are `0`, because the stored row has
  no separate counter;
- `tools_offered` is the tool set the platform makes available to the model in
  the conversation (see the definition below);
- a call is `ok: true` only when the harness marked it `executed`;
- `jev` is the first decided gate in the stored Jev record, or `null` when the
  instance ran with the key and had no gate decision; when the key is absent it
  is `{"gate": "unavailable", "decision": "missing_typesafe_key"}`;
- `model` is `timings_json.model` and `ts` is the stored finish instant in
  UTC.

`export_turns.py` refuses to export a completed turn without a client clock,
because `wall_ms` is never the engine clock. `client_timings.json` is written
by `run_case.py` in the output directory and carries the conversation id and
one entry per turn, numbered from 1 in the order the client sent the messages.
An export with the sidecar of another conversation, or with a different turn
count, fails instead of mixing clocks.

### Definition of `tools_offered`

For every harness in the benchmark, `tools_offered` is the set of tools the
platform makes available to the model in the conversation. When the Jev cuts
tools in one specific turn, that appears in the input tokens of the turn and in
the Jev decision, not in `tools_offered`.

The harness stores `tools_json.names` as the set of tools the model **called**
in the turn, not the set it was offered, and
`bench/measure/poph_reader.py` reads it that way. The adapter does not change
that reader: `export_turns.py` replaces the offered set with the enabled tool
set of the agent, read from the stored agent instructions, which is the set the
turn request carries.

### Tool arguments

The harness omits the arguments of HTTP tools from the stored turn, so the
stored value is the string `"null"`. The mock API receives the real arguments
and writes them to its optional call log (`--call-log`, one JSON line per call
with the tool name, the arguments, the idempotency key and the instant).
`export_turns.py` reads that log and fills `tool_calls[].args` with the
arguments the mock API received, matching the adapter turn id in the
idempotency key. Without the log the placeholder from the reader stays in the
record.

### Jev call metrics

`jev_calls.jsonl` is a sidecar with one line per turn, because the fixed
BENCH-02 `jev` field only carries the gate and the decision. The sidecar joins
on `(case_id, harness, run, turn)` and carries `calls` (the Jev requests made
in the turn), `questions`, `cached`, `ms`, `tokens`, `input_tokens`,
`output_tokens`, `decisions` and `failure`, read from the stored Jev record.
A turn that ran without the Jev has `calls` and `questions` at `0`, `ms` at
`null` and no decisions, so the report can count the Jev decisions and the
model calls they avoided without guessing.

`text` is the assistant message stored for the same `turn_id`. The export
refuses a completed turn without a reply and a record that does not validate,
so a broken run fails at export time instead of entering the comparison.

## Files

| File | Purpose |
| --- | --- |
| `poph-bench.toml` | instance template, fixed endpoint, no key value |
| `tools.toml` | the six HTTP tools and their contract schemas |
| `agent-instructions.json` | agent prompt with the six tools enabled |
| `agent-instructions-v2.json` | V2 agent prompt and policy, selected by `--v2` |
| `tools-v2.toml` | V2 HTTP tools, with the order PII fields, selected by `--v2` |
| `agent-jev-v2.json` | V2 guard configuration written on the agent by `--v2` |
| `run_case.py` | provisions the instance, opens the session, exports the records |
| `export_turns.py` | reads one conversation from `harness.db`, writes the JSONL |
| `chat_relay.py` | adds the provider session header during a run |
| `test_*.py` | standard-library `unittest` coverage for the adapter |

Each run writes these files in its output directory:

| File | Content |
| --- | --- |
| `client_timings.json` | the client clock of every turn, read back by the export |
| `turns.jsonl` | one record per assistant turn |
| `conversations.jsonl` | one record per conversation |
| `jev_calls.jsonl` | one record per turn with the Jev call metrics |
