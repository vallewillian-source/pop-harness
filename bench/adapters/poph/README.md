# POP Harness adapter for the benchmark

This directory runs the POP Harness as one competitor of the benchmark. It
creates a private instance, declares the six contract tools as internal HTTP
tools, sends the first message of one case, waits for the turn and exports the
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
the key file and this repository checked out with `bench/`.

```bash
export BENCH_OPENCODE_KEY="$(cat ~/.secrets/opencode-go-bench)"
python3 bench/adapters/poph/run_case.py --case faq-001 --harness pop-harness --out /tmp/bench-06
```

`run_case.py` starts everything it needs. It is safe to run it again: it creates
a new adapter conversation for every run and overwrites the two output files.

The command prints the case, the number of turns, the tool names the harness
offered and the calls the mock API executed. It never prints the key.

Inspect the result:

```bash
python3 -c "import json;ls=[json.loads(l) for l in open('/tmp/bench-06/turns.jsonl')];print(len(ls));print(sorted(ls[0].keys()));print(ls[0]['tools_offered'])"
```

Export an existing conversation again, for example after a failure in the
export step only:

```bash
python3 bench/adapters/poph/export_turns.py \
  --db ~/.cache/poph-bench/harness.db \
  --conversation-id <conversation-id> \
  --out /tmp/bench-06
```

The pair `--case-id faq-001 --run 1` selects the newest conversation for that
case and run when the conversation id is not known.

Run the adapter tests:

```bash
python3 -m unittest discover -s bench/adapters/poph -v
```

## What the command does

1. Writes `bootstrap.toml` and `runtime.toml` under the data directory from
   `poph-bench.toml` and `tools.toml`, replacing only the data directory and
   the organization id.
2. Runs `poph migrate` and creates the `bench-harness` organization when it is
   absent.
3. Creates the `bench-assistant` agent with the fixed provider, model and
   temperature, and writes `agent-instructions.json` so the six tools are
   enabled.
4. Creates a fresh organization token for the run and keeps it in memory. The
   token command is the only place the value exists.
5. Starts the mock API when `127.0.0.1:18777` is not already healthy, starts
   the relay and starts `poph serve` with `BENCH_OPENCODE_KEY`,
   `POPH_HTTP_TOOL_BENCH` and `POPH_LLM_URL_BASE` in its environment.
6. Calls `POST /admin/v1/orgs/{org}/agents/{agent}/adapter-conversations` with
   the channel `email` and a unique external reference
   `<case_id>:<run>:<nonce>`.
7. Calls `POST /admin/v1/orgs/{org}/adapter-conversations/{id}/turns` with
   `first_message` from `bench/cases/cases.jsonl` and polls the turn until it
   succeeds or fails.
8. Stops the services it started and exports the conversation.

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

`tools.toml` declares the six tools for the organization. The names are the
contract names: `search_knowledge`, `get_order`, `start_exchange`,
`list_slots`, `book_slot` and `transfer_to_department`. Each block points to
`http://127.0.0.1:18777/tools/<name>`, and the parameters are copied from
`bench/mock-api/tools.json` without a rewrite.

`agent-instructions.json` enables exactly those names. The harness validates
the names against the organization's HTTP declarations when the instructions
are written.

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

`turns.jsonl` has one object per completed assistant turn and
`conversations.jsonl` has one object per conversation. Both join on
`(case_id, harness, run)`.

Values come from the stored turn through `bench/measure/poph_reader.py`:

- `wall_ms` is `timings_json.total_ms` and `internal_ms` is
  `timings_json.assembly_ms`;
- `input_tokens` and `output_tokens` are the stored counters;
- `reasoning_tokens` and `cache_read_tokens` are `0`, because the stored row has
  no separate counter;
- `tools_offered` is `tools_json.names` and a call is `ok: true` only when the
  harness marked it `executed`;
- `jev` is the first decided gate in the stored Jev record, or `null` when the
  instance ran without a gate decision;
- `model` is `timings_json.model` and `ts` is the stored finish instant in
  UTC.

`text` is the assistant message stored for the same `turn_id`. The export
refuses a completed turn without a reply and a record that does not validate,
so a broken run fails at export time instead of entering the comparison.

## Files

| File | Purpose |
| --- | --- |
| `poph-bench.toml` | instance template, fixed endpoint, no key value |
| `tools.toml` | the six HTTP tools and their contract schemas |
| `agent-instructions.json` | agent prompt with the six tools enabled |
| `run_case.py` | provisions the instance, runs one case, exports the records |
| `export_turns.py` | reads one conversation from `harness.db`, writes the JSONL |
| `chat_relay.py` | adds the provider session header during a run |
| `test_*.py` | standard-library `unittest` coverage for the adapter |
