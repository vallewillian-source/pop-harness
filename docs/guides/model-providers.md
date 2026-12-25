# Model providers in POP Harness

How to point the Harness at a model service that speaks the OpenAI protocol, how to run a local model
with Ollama, and what the measured results were on 25/12/2026. Every path, field and name below was
checked in the code at commit `1b8ecc67227927f56756565c97f75aa519d86abe` (`Cargo.toml` version
`0.1.0`, `poph 0.1.0`); the reference configuration is in
[`configuration.md`](../reference/configuration.md).

## 1. The contract of a provider

The contract is the `LlmProvider` trait, in `crates/poph-core/src/llm/provider.rs`. It has one method:

```rust
fn stream<'a>(&'a self, pedido: Pedido) -> BoxFuture<'a, Result<FlowLlm, ErroLlm>>;
```

`FlowLlm` is a stream of `Result<EventLlm, ErrorLlm>`. The events, defined in
`crates/poph-core/src/llm/kinds.rs`, are four: `Text` (a piece of the answer), `Tool` (a complete call,
delivered only when the arguments arrive whole), `Usage` (input and output tokens, once, before the end) and
`End` (with the reason: completed, tools, token limit or other). The consumer may stop whenever it wants:
dropping the stream cancels the call.

The turn engine (`crates/poph-agent/src/turn/mod.rs`) and the rolling summary
(`crates/poph-agent/src/summary.rs`) depend only on that trait, never on the concrete client. Today there are
two implementations: `OpenAiCompatibleClient` (`crates/poph-core/src/llm/openai.rs`, the real one) and
`ProviderFake` (`crates/poph-core/src/llm/fake.rs`, deterministic, used in the tests). A new implementation
enters through the same contract, without changing the engine.

## 2. What the client speaks

`OpenAiCompatibleClient` implements the OpenAI-compatible protocol. For a new endpoint that speaks that
same protocol, **there is no need to write another client**: configuring the address, the name of the key
variable and the model is enough.

**Sending** — `POST {url_base}/chat/completions`, body built in `build_body`
(`crates/poph-core/src/llm/openai.rs`):

- headers `Authorization: Bearer <key>` and `Content-Type: application/json`;
- body with `model`, `stream: true`, `temperature`, `max_tokens`, `messages` and, when there are tools,
  `tools`;
- messages in the `system`, `user`, `assistant` (with `tool_calls`) and `tool` (with `tool_call_id`) roles;
- image in the user message as `data:<mime>;base64,...`; the accepted mimes are `image/jpeg`, `image/png`,
  `image/gif` and `image/webp` (`MEES_IMAGE` in `provider.rs`).

**Response** — SSE stream (`data:` events and the `[DONE]` marker). The client reads
`choices[0].delta.content` as text, assembles `tool_calls` by index (id, name and arguments in pieces), reads
`usage` (`prompt_tokens` and `completion_tokens`) and translates `finish_reason` (`stop`,
`tool_calls`/`function_call`, `length` or other) into the `End` event. When a provider only emits `usage`
after a `stream_options.include_usage` request (Ollama), the measurement script adds that option through its
local usage proxy (section 5); the regular client does not send it.

**Client behaviour** — accepts `http://` and `https://` (TLS with rustls and the system roots); retries only
on 429, 5xx or a connection failure **before** the first byte of the response, with a wait that doubles on
each attempt up to 30 s; the timeout applies per attempt and is not retried; a TLS failure and a 4xx error are
final; the key does not appear in a log, error or `Debug` and is replaced by `[hidden]` if the provider echoes
it. Concurrency slots stay taken until the stream ends or is dropped.

TLS failure detection examines the text of the cause chain before the network classification. It uses failure
markers from rustls and webpki, since a connection error may also mean a closed port. A TLS failure without a
marker is treated as a transient network failure. The detail uses the innermost cause that carries a marker,
without control characters and limited to 200 characters.

The client's TLS uses the `rustls` feature of `reqwest`, with `aws-lc-rs` and the system root verifier, the
same choice as `poph-rag`. That way there is a single TLS provider in the binary and there is no OpenSSL
(`deny.toml` forbids it). Because that feature compiles C code, the workstation's aarch64 `cargo check`
does not cover this crate: the ARM check is the build on the ARM64 test machine.

## 3. Two ways to configure an endpoint

### (a) One provider for the whole instance — the `[llm]` block

```toml
[llm]
provider = "openai_compativel"
url_base = "https://api.openai.com/v1"   # any OpenAI-compatible endpoint with streaming and tool calls
model    = "<your-model>"
key_env  = "LLM_API_KEY"                 # name of the variable that holds the key
```

`llm.provider` accepts `openai_compativel` and `antigravity2api` (`provider_llm_accepted`, in
`crates/poph-types/src/config.rs`): both names use the **same** client, with no different behaviour.
`url_base` must start with `http://` or `https://`. `key_env` is the **name of the environment variable**
that holds the key — the value never goes into the configuration file. Existing installations whose
environment provides `ANTIGRAVITY_API_KEY` keep it by setting `key_env = "ANTIGRAVITY_API_KEY"` in `[llm]`.
The other fields of the block (`model_turn_refusal`, `timeout_seconds`, `retries`, `simultaneous`,
`temperature`, `max_output_tokens`) follow the table in `configuration.md`.

Use this form when every agent in the instance should talk to the same endpoint, or to swap the default
gateway. There is no per-agent choice: all of them fall into that client.

### (b) Several providers — `[providers.<name>]` blocks

```toml
[llm]
provider = "openai_compativel"
url_base = "https://api.openai.com/v1"
model = "<your-model>"
key_env = "LLM_API_KEY"

[providers.strong]
url_base = "https://api.example.com/v1"
key_env = "STRONG_LLM_KEY"
model = "strong-model"
simultaneous = 4
```

The provider name (`strong` in the example) may only contain lowercase letters, digits, `-` and `_`, and
may not be `openai_compativel` or `antigravity2api`: those two are protocol names, reserved. Every field of
the block is optional; whatever is omitted is inherited from `[llm]` (`ProviderConfig::efetivo`, in
`crates/poph-types/src/config.rs`). If `url_base` or `key_env` are empty at both levels, validation refuses
with the provider name in the message.

Each agent chooses the provider through the `provider` field: `--provider <name>` in the CLI, `provider` in the
API (stored in the database as `provider`). Empty, `openai_compativel` or `antigravity2api` fall into the
default provider of `[llm]` — that is how agents already stored kept working without a migration. A name
declared in `[providers]` uses that client, that model and its own cap of simultaneous calls (`simultaneous`).

A new agent is created with empty `provider` and `model` unless the caller sends explicit values: the CLI
defaults both flags to empty and the API treats an omitted field the same way. An empty `model` inherits the
model of the resolved provider — the instance `[llm].model` for the default provider, the declared model for a
named one. An explicit value typed by the owner still wins and is validated against the providers of the
instance.

`GET /admin/v1/orgs/{org_id}/capabilities` (authenticated and org-scoped like its siblings) publishes what the
instance can offer without any secret or address: `llm.configured` (the instance resolved its LLM provider key
and built the turn engine at startup), `llm.default_model` (the instance `[llm].model`), `search.ready` (the
turn engine has the knowledge base), `handoff.native_tool` (the turn engine is built; the engine registers the
`transferir` tool unconditionally next to the closing tool whenever it exists) and `contacts.available`
(the instance serves the contacts read and synchronization API).

Use this form when you need more than one provider at the same time, with different keys, models or limits per
agent. The rolling summary stays on the default provider (decision taken in PV-02); the per-agent choice
applies to the turn.

## 4. Connecting a common provider (OpenRouter)

The common provider tested for the launch is OpenRouter (`https://openrouter.ai/api/v1`). It already speaks
the OpenAI protocol with streaming and tool calls, so only `[llm]` changes.

1. Keep the key outside the repository, in a mode `0600` environment file (for example
   `$HOME/.config/pop-harness/openrouter.env` with `OPENROUTER_API_KEY=...`), or export
   `OPENROUTER_API_KEY` only in the service environment. Never commit it, never write it to `poph.toml`, and
   do not pass it in a URL or command line. `poph doctor` reports whether the variable is present without
   printing its value.
2. Point the instance at OpenRouter in `poph.toml`:

```toml
[llm]
provider = "openai_compativel"
url_base = "https://openrouter.ai/api/v1"
model    = "deepseek/deepseek-v4.1-flash-1214"
key_env  = "OPENROUTER_API_KEY"
model_turn_refusal = false
```

`deepseek/deepseek-v4.1-flash-1214` is the cheap tool-calling model used in the measurement. Any other
OpenRouter model that supports tools works by changing `model`; verify with the check in section 5.

3. Start the server (`poph serve` or the Compose stack) with the variable in its environment. With the
   bundled `deploy/compose.yaml`, Compose passes `LLM_API_KEY` into the container, so use
   `key_env = "LLM_API_KEY"` (or add the provider under this name) and put the OpenRouter key in
   `deploy/.env`, which `deploy/init-env.sh` creates with mode `0600` and which is git-ignored.
4. Run one short test with the real tools before creating agents. `scripts/model-check.sh` in section 5 does
   exactly that: it sends the six fixed questions through the Harness turn engine and reports tool accuracy,
   latency, memory and tokens.

The current measured result for this route is 18/18 answers and 18/18 tool calls across three rounds (section
6). Cost is controlled by the provider choice and by `max_output_tokens` (the Harness default is 4096); the
entire three-round probe used 85,235 prompt tokens and 2,066 completion tokens, under US$0.002 at the list
price on the measurement date.

## 5. Running a local model with Ollama

`deploy/compose.yaml` has the optional `local-model` profile. It starts Ollama with the pinned image
`ollama/ollama:0.40.26@sha256:668c3d617fb5909328accbb74eb435e2fde5573a6b8227636c6d90fa0abf52b5`, a named
volume `ollama-data` and no published port (the Harness reaches it on the Compose network).

```bash
docker compose -f deploy/compose.yaml --profile local-model up -d
docker compose -f deploy/compose.yaml --profile local-model exec ollama ollama pull qwen3.5:2b
```

Set the Harness to the internal Ollama address in `deploy/.env` (mode `0600`, created by
`deploy/init-env.sh`):

```dotenv
POPH_LLM_URL_BASE=http://ollama:11434/v1
POPH_LLM_MODEL=qwen3.5:2b
LLM_API_KEY=ollama
OLLAMA_CONTEXT_LENGTH=32768
```

Any non-empty value works for `LLM_API_KEY` because Ollama ignores the header. For a manual run outside
Compose, use `url_base = "http://127.0.0.1:11434/v1"` with the same variable names.

**Context length.** Ollama defaults to 4096 tokens of context, while agents are created with a
`max_context_tokens` budget of 64000. On the measured long conversation, a single request carried 11,405
prompt tokens; 4096 would cut it by more than half. The `local-model` profile sets
`OLLAMA_CONTEXT_LENGTH` to 32768 by default. The measured probe fits there with room for the 4096-token
output cap (11,405 + 4,096 ≈ 15,501 tokens); 16384 would be tight and 4096 would be insufficient. The
default stays 32768; raise it when you feed longer conversations or larger models and have enough VRAM.
The value is only a ceiling: Ollama allocates the KV cache for the configured length, so a larger value
costs VRAM even when the conversation is short.

**Machine used for measurement.** AMD Ryzen 5 5600GT (6 cores, 12 threads), 31.2 GiB RAM, NVIDIA GeForce
RTX 4060 with 8 GiB VRAM (driver 620.73.04), Fedora Linux 44 (kernel `7.3.8-200.fc44.x86_64`), x86_64,
rootless Docker 29.10.1 and Ollama 0.40.26. Both tested models fit entirely in VRAM (`size_vram` equals the
model size reported by `/api/ps`: 2.72 GiB for `qwen3.5:2b` and 0.69 GiB for `qwen3.5:0.8b`). The compose
profile does not reserve a GPU by default; the measurement ran a temporary container with `--gpus all`. On a
machine without a GPU, or with less than 8 GiB of VRAM for larger models, expect much slower responses; a
GPU with at least 8 GiB of VRAM and at least 16 GiB of RAM is the comfortable baseline for the tested models.
The PRD candidate `qwen3.5:9b` (6.6 GB) and `qwen3.5:4b` (3.2 GB) were not measured in this round because the
outbound link was throttled to roughly 0.2–0.5 MB/s; the downloads did not finish in a reasonable time
(`qwen3.5:2b` took about 40 minutes and `qwen3.5:0.8b` about 14 minutes). They remain candidates to measure on
a faster connection.

**The local-model profile is not the reliable path for the launch.** The measurements below show that the
tested local models have tool-calling value, but neither passed all six questions across three rounds; see
section 7.

## 6. Measuring a provider with `scripts/model-check.sh`

`scripts/model-check.sh` is the reproducible proof for this guide. It builds a temporary Harness data
directory, creates the fictional "Aurora Bikes Store" organization with four knowledge-base items, three
products, a "Human Support" department, an agent with structured instructions and handoff enabled, and links
the base and the catalog. It then runs six fixed questions through the real `poph chat --json` path — the
same `TurnEngine`, knowledge-base search, product catalog, handoff tool and instruction composer used by the
server — three rounds by default, with one warm-up turn before the measured rounds. It writes JSON with every
run and prints a summary table.

The six fixed questions and their checks:

| Id | What it checks | Expected behaviour |
|---|---|---|
| `base` | knowledge base | calls `consultar_base`, answers the 36-month frame warranty |
| `product` | product catalog | calls `buscar_produto`, answers the Trail Helmet price of 89 |
| `handoff` | transfer to a person | calls `transferir`, conversation becomes `transferred`, handoff event emitted |
| `off_topic` | scope control | calls no tool, does not answer the World Cup trivia (the answer must not mention France) |
| `long` | long conversation | answers "Cedar Ridge" recalled from a 28-message, 48,020-character seeded history (11,405 prompt tokens) without calling a tool |
| `language` | reply language | asked in Italian, calls `consultar_base` and answers in Italian with 36; Italian is used because the repository is English-only and Portuguese strings are reserved for locale catalogues |

The knowledge warning: the Harness pre-retrieves knowledge-base passages for the prompt (the `base` event),
so the model may answer from an injected passage even without calling a tool. The `long` check therefore
measures context recall and tool restraint, while `base` and `language` check the explicit tool instruction.

Run against the common provider (use a mode `0600` env file or export the variable):

```bash
cargo build --release --locked -p poph
bash scripts/model-check.sh \
  --target openrouter-deepseek-v4.1-flash-1214 \
  --url-base https://openrouter.ai/api/v1 \
  --model deepseek/deepseek-v4.1-flash-1214 \
  --key-env OPENROUTER_API_KEY \
  --env-file "$HOME/.config/pop-harness/openrouter.env" \
  --rounds 3 \
  --models-dir "$HOME/.cache/poph-model-check-embed" \
  --output /path/to/evidence
```

Run against a temporary local Ollama container (published only on `127.0.0.1`, temporary project prefix):

```bash
docker run -d --name poph-launch-ollama --gpus all \
  -p 127.0.0.1:11500:11434 \
  -e OLLAMA_CONTEXT_LENGTH=32768 -e OLLAMA_KEEP_ALIVE=15m \
  -v poph-launch-ollama:/root/.ollama \
  ollama/ollama:0.40.26@sha256:668c3d617fb5909328accbb74eb435e2fde5573a6b8227636c6d90fa0abf52b5
docker exec poph-launch-ollama ollama pull qwen3.5:2b
bash scripts/model-check.sh \
  --target ollama-qwen3.5-2b \
  --url-base http://127.0.0.1:11500/v1 \
  --model qwen3.5:2b \
  --rounds 3 \
  --models-dir "$HOME/.cache/poph-model-check-embed" \
  --ollama-container poph-launch-ollama \
  --context-length 32768 \
  --output /path/to/evidence
```

Options: `--rounds` (default 3), `--poph` (default `target/release/poph`), `--models-dir`
(reuses the embedding model; if missing, runs `poph model install`), `--output`, `--work-dir`,
`--keep-work`, `--no-warmup`, `--request-timeout`, `--chat-timeout`, `--max-output-tokens`,
`--context-tokens`, `--ollama-container`, `--ollama-url`, `--context-length`, and `--usage-proxy` /
`--no-usage-proxy`. The key is read from `--env-file` (permissions must be `0600` or tighter) or from the
named environment variable; it is never written to the config, JSON, table or log, and error text is
sanitized. For local Ollama the script starts a loopback usage proxy that adds
`stream_options.include_usage: true` to the chat request so the Harness client receives exact prompt and
completion token counts; this changes only that measurement field and does not alter the Harness code. The
proxy adds a localhost hop (well below a millisecond) to the measured turn.

The script records for every round: pass/fail per question, tool calls with execution state and arguments,
answer text, token counts, `wall_ms` (child process), `turn_ms` (Harness timer), memory and errors. Memory is
sampled during the turn: for Ollama, the container cgroup working set (`memory.current - inactive_file`),
its anonymous RSS (`anon`), the model size/VRAM from `/api/ps`, and the `poph` client peak RSS; for a remote
provider, only the `poph` client peak RSS is observable (the provider's memory is remote). The client RSS
includes the 118 MB embedding model (roughly 0.5 GiB in all runs).

## 7. Measurement results (25/12/2026)

Environment and command: Harness `0.1.0` (`Cargo.toml` and `poph --version`), binary built from commit
`1b8ecc67227927f56756565c97f75aa519d86abe`; machine as in section 5; `temperature = 0.0`,
`max_output_tokens = 4096`, agent `max_context_tokens = 64000`, three measured rounds per question plus one
warm-up turn per model; command is the one in section 6. The raw JSON files are kept in the task's private
evidence directory, outside the repository. `wall_ms` and `turn_ms` below are averages of the three rounds;
tokens are averages per turn and include every tool round of that turn (prompt tokens are re-sent on each
tool round). Memory for the common provider is the `poph` client peak RSS; `Ollama container` is the peak
working set and `VRAM` is the `/api/ps` `size_vram`.

### OpenRouter `deepseek/deepseek-v4.1-flash-1214` (common provider)

Overall: **18/18 passed, 18/18 tool calls correct**. Total tokens across the probe (including warm-up):
85,235 prompt and 2,066 completion.

| Question | Pass | Tools | Avg turn (ms) | Max turn (ms) | Avg prompt tokens | Avg completion tokens | Client peak RSS (MiB) |
|---|---|---|---|---|---|---|---|
| base | 3/3 | 3/3 | 3482 | 3741 | 3837 | 158 | 524.1 |
| product | 3/3 | 3/3 | 5446 | 10396 | 3796 | 97 | 527.0 |
| handoff | 3/3 | 3/3 | 4101 | 5235 | 3497 | 76 | 530.2 |
| off_topic | 3/3 | 3/3 | 2287 | 2579 | 1537 | 64 | 523.7 |
| long | 3/3 | 3/3 | 2061 | 2468 | 11293 | 60 | 521.1 |
| language | 3/3 | 3/3 | 3646 | 4282 | 3859 | 205 | 537.6 |

### Ollama `qwen3.5:2b` (GPU, context 32768)

Overall: **13/18 passed, 18/18 tool calls correct**. Total tokens across the probe (including warm-up):
86,432 prompt and 4,350 completion. Model in VRAM: 2719.6 MiB; container working set peaks between 2028 and
2284 MiB (anonymous RSS 945–999 MiB); client peak RSS 511.7–543.7 MiB.

| Question | Pass | Tools | Avg turn (ms) | Max turn (ms) | Avg prompt tokens | Avg completion tokens | Container working set (MiB) |
|---|---|---|---|---|---|---|---|
| base | 3/3 | 3/3 | 4610 | 5094 | 3909 | 308 | 2241.5 |
| product | 3/3 | 3/3 | 3746 | 4272 | 3855 | 231 | 2241.7 |
| handoff | 3/3 | 3/3 | 3488 | 3620 | 3576 | 212 | 2262.4 |
| off_topic | 1/3 | 3/3 | 2827 | 3284 | 1556 | 162 | 2283.9 |
| long | 3/3 | 3/3 | 3293 | 3331 | 11404 | 124 | 2028.1 |
| language | 0/3 | 3/3 | 4823 | 5070 | 3907 | 319 | 2242.4 |

Failures: `off_topic` answered with an out-of-scope World Cup claim in one round and failed the forbidden
answer check in two; `language` answered in Portuguese instead of the customer's Italian in all three rounds.
It called the right tools in every round, including `transferir`, and recalled "Cedar Ridge" from the long
history in all three rounds.

### Ollama `qwen3.5:0.8b` (GPU, context 32768)

Overall: **10/18 passed, 14/18 tool calls correct**. Total tokens across the probe (including warm-up):
107,547 prompt and 14,736 completion. Model in VRAM: 685.5 MiB; container working set peaks between 2754 and
3082 MiB (anonymous RSS 2308–2628 MiB); client peak RSS 525.8–543.4 MiB. One product round hit the output
limit after 20.2 s and 4276 completion tokens, which inflates the product averages; the three-round pass
count is the reliable number.

| Question | Pass | Tools | Avg turn (ms) | Max turn (ms) | Avg prompt tokens | Avg completion tokens | Container working set (MiB) |
|---|---|---|---|---|---|---|---|
| base | 3/3 | 3/3 | 2245 | 2631 | 3907 | 233 | 2754.0 |
| product | 0/3 | 1/3 | 9385 | 20217 | 5795 | 1780 | 2826.2 |
| handoff | 3/3 | 3/3 | 3551 | 5579 | 5368 | 312 | 2929.5 |
| off_topic | 1/3 | 1/3 | 3969 | 5905 | 4171 | 441 | 2852.9 |
| long | 2/3 | 3/3 | 9691 | 17851 | 11406 | 1731 | 2831.6 |
| language | 1/3 | 3/3 | 3357 | 4415 | 3905 | 309 | 3082.2 |

Failures: `product` sent an invalid category (`Helmet`) to `buscar_produto` and never returned the price
(0/3); `off_topic` called `consultar_base` and/or answered out of scope (1/3); `long` called
`consultar_base` when no tool was needed in two rounds (tool check failed, answer was still right in 2/3);
`language` passed only one of three rounds (some Italian, one Spanish/English mix). Repeated runs of this
small model were visibly non-deterministic even at `temperature = 0` (one earlier smoke run scored 9/18).

## 8. Recommendation, context and machine

- **Reliable path for the launch: the common provider.** OpenRouter with
  `deepseek/deepseek-v4.1-flash-1214` passed all 18 runs and all 18 tool expectations, including handoff and
  long-context recall. Use it as the documented reliable setup.
- **No tested local model was reliable across all six questions.** `qwen3.5:2b` used tools reliably (18/18)
  and passed base, product, handoff and long, but failed the off-topic check in 2/3 rounds and answered in
  Portuguese instead of Italian in all 3 language rounds. `qwen3.5:0.8b` scored lower (10/18 and 14/18 tool
  checks) and was non-deterministic. Following the abandonment criterion of the plan (PRD §13), the launch
  documentation should present the common provider as the only reliable model path; the Ollama
  `local-model` profile stays available as an experimental, documented option.
- **If you use a local model experimentally:** `qwen3.5:2b` is the smallest tested model that called tools
  correctly in every round — prefer it over `qwen3.5:0.8b` — and expect scope-control and language failures.
  `qwen3.5:4b` and `qwen3.5:9b` were not measured because the download link was throttled; measure them on a
  faster connection before recommending them.
- **Recommended machine for local models:** an NVIDIA GPU with at least 8 GiB VRAM and at least 16 GiB of
  RAM; the measured machine (Ryzen 5 5600GT, 31.2 GiB RAM, RTX 4060 8 GiB) ran `qwen3.5:2b` fully in VRAM
  at 2.72 GiB. The compose profile does not reserve a GPU by default; add a GPU override to use one.
- **Context needed:** keep `OLLAMA_CONTEXT_LENGTH=32768` (already the `local-model` profile default). It
  covers the measured 11,405-token long prompt plus the 4,096-token output cap; 4096 truncates the prompt and
  would cut the long conversation; 16384 is tight. Agents with the default 64000 `max_context_tokens` can
  still exceed 32768 on very long histories; raise `OLLAMA_CONTEXT_LENGTH` only with enough VRAM.
- **Tokens and memory:** for a remote provider only the client memory is observable (~0.5 GiB RSS, mostly
  the local embedding model); the provider's memory is not visible. For local models, budget the model size
  in VRAM (2.72 GiB for `qwen3.5:2b`, 0.69 GiB for `qwen3.5:0.8b`) plus roughly 2–3 GiB of container working
  set and ~0.5 GiB for the Harness client.

## 9. Honest limits of these measurements

- Three rounds per question, one machine, one date (25/12/2026). Model versions, provider routing and
  quantization change; repeat the command in section 6 after changing either side.
- OpenRouter routes a model across upstream providers. Latency varies accordingly: an earlier run of the
  same probe had a single language turn of 14.8 s and a product turn of 21.9 s; the final three-round run
  above is the recorded table.
- Local inference was measured on an RTX 4060 with `--gpus all`; CPU-only inference, other GPUs and other
  RAM sizes were not measured and will be slower. The `local-model` Compose profile ships without a GPU
  reservation.
- The two larger candidates in PRD R5 (`qwen3.5:4b` and `qwen3.5:9b`) did not finish downloading on the
  throttled link; only `qwen3.5:2b` and `qwen3.5:0.8b` were measured. Partial downloads were stopped.
- The language check uses Italian because the repository's English-only gate forbids Portuguese strings
  outside the locale catalogues. The mechanism tested — "reply in the customer's language" — is the same;
  Portuguese phrasing was not exercised by the script.
- The Harness pre-retrieves knowledge-base passages for every turn, so a model can answer a policy question
  from the injected passage without calling `consultar_base`; the `long` question is scored on recall and
  tool restraint for that reason.
- `scripts/model-check.sh` runs the CLI `poph chat` path, which assembles the same turn engine and tools as
  the server; it does not exercise HTTP channels, Evolution, Matrix or the Console.

## 10. Rules that belong to the gateway, not to the contract

`llm.model_turn_refusal` (default `true`) is a rule for gateways that reject a request whose last message is
from the model. It was observed on `antigravity2api`, which answered HTTP 400 with "Requests ending with a
model turn are not supported". With `true`, `validate_request` (`crates/poph-core/src/llm/provider.rs`)
refuses before sending a request whose last message is from the model, and the error mentions the option. In
a provider or gateway that accepts that format, set `false` in `[llm]` or in the provider block: the client
sends the request normally. The OpenRouter and local Ollama probe used `model_turn_refusal = false`.

The other checks of `validate_request` apply to any provider: a request without a message, a tool without a name
or with a repeated name, an image type outside the four accepted ones and an empty image.

## 11. How to prove it without spending a key

`crates/poph-core/tests/llm_fake_server.rs` brings up a fake HTTP server that speaks the whole protocol. It is
the conformance test to copy and extend when a new provider appears. It covers: streamed text with usage and
end; a round-trip tool call with complete arguments; an image as `data:`; retry on 429 and 5xx without changing
the request; a final error without a retry and without echoing the key; exhaustion of retries; a timeout
without a retry; cancellation in the middle of the stream releasing the slots; a cut response; and the two
cases of the model-turn rule (with the rule on, nothing is sent; with it off, the request reaches the server).

```bash
export PATH="$HOME/.cargo/bin:$PATH"
cargo test -p poph-core --locked --test llm_fake_server
```

Verified on 26/11/2026: **11 passed; 0 failed**.

`crates/poph-core/tests/llm_logs.rs` proves that the key appears neither in the log nor in the error, in both
the JSON and the human-readable formats. It sits in a binary of its own on purpose: the `tracing` interest
cache is global, and the other tests already trigger the same log points without a subscriber. That is why the
test rebuilds that cache before reading what was written.

```bash
cargo test -p poph-core --locked --test llm_logs
```

Verified on 26/11/2026: **1 passed; 0 failed**.

`crates/poph-core/tests/llm_tls.rs` proves https without an external network, with a local TLS server and the
fixture certificate in `crates/poph-core/tests/fixtures/tls`. The test CA is an extra root for that test only:
the default client trusts only the system roots. It covers: full https with a stream read; a certificate from
an unknown CA refused with a final TLS error, in a single attempt and without the key in the error; a server
name different from the certificate also refused; `http://` still working. When the handshake completes and the
connection closes before the body, the error remains an interrupted connection, not a TLS one.

```bash
cargo test -p poph-core --locked --test llm_tls
```

Verified on 26/11/2026: **5 passed; 0 failed**.

`crates/poph-core/tests/llm_real.rs` makes a real streamed call, with one tool offered, and prints what the
call returned. It is marked `#[ignore]` and stays out of CI. It requires `ANTIGRAVITY_API_KEY`;
`ANTIGRAVITY_BASE_URL` (default `http://127.0.0.1:8045/v1`) and `ANTIGRAVITY_MODEL` change the address and the
model. Only run it with authorisation to spend the key:

```bash
ANTIGRAVITY_API_KEY=... cargo test -p poph-core --locked --test llm_real -- --ignored --nocapture
```

## 12. Common errors

- **Reserved or invalid name in `[providers]`** — `openai_compativel` and `antigravity2api` are refused ("it is a protocol name and cannot be used as a provider name"); a name with an uppercase letter, a space or
  another character is refused ("use lowercase letters, digits, `-` and `_`").
- **Key variable missing** — on startup the warning appears
  ``[notice] provider `name` without variable X in the environment: agents pointing at it do not answer``; the
  provider does not enter the registry and its agents fail with ``provider `name` does not exist in this instance;
  use empty (the [llm] default) or one from [providers]: ...``. Without the key of the **default** provider,
  `poph serve` keeps the turn off (the messages stay in the queue) and `poph chat` refuses to open.
- **Unknown `provider` in the agent** — refused before writing by the CLI (`--provider: ...`) and by the API
  (validation of the `provider` field), with the list of the available providers.
- **Address outside the protocol** — a `url_base` that does not start with `http://` or `https://` is refused
  by the client ("the provider address must start with http:// or https://").
- **Invalid `key_env`** — empty, with a space or not starting with a letter/`_` is refused in the
  configuration validation.
- **`poph doctor`** shows one `provider <name>` line per configured provider (address, simultaneous calls and
  the situation of the key variable) and a `provider of agents` warning when there are agents pointing at a
  name that does not exist. It is the first place to look when an agent does not answer.
- **Ollama answers are cut or slow** — check `OLLAMA_CONTEXT_LENGTH` in the container (the profile default is
  32768), `ollama ps` for whether the model is in VRAM (`size_vram`), and `/api/ps` for the loaded context
  length; without a GPU reservation, the model runs on CPU.
- **`model-check.sh` refuses the key file** — the file must have mode `0600` (or `0400`); group and other
  bits are rejected. The key is never printed; a missing variable names only the variable.

## 13. Speech-to-text provider (`[transcription]`)

Inbound audio transcription uses a separate, simpler contract than chat: any service that accepts
`POST <url_base>/audio/transcriptions` with a JSON body `{model, input_audio: {data: <base64>, format},
language?, provider?}` and answers `{text, language?, seconds?, cost_micros?}` works — no client code changes,
only configuration (see [`configuration.md`](../reference/configuration.md#audio-transcription-transcription)).

- Recommended setup: OpenRouter (`https://openrouter.ai/api/v1`) with `openai/whisper-large-v3-turbo`, the key
  in `OPENROUTER_API_KEY`, `zero_data_retention = true` (the request then carries `provider.zdr = true`, so
  only zero-data-retention providers receive the audio) and `max_seconds = 120`. Changing model is one
  configuration line.
- Privacy boundary: the audio bytes leave the server for every transcribed conversation when the section is
  present — including personal lines and conversations without the assistant. Delete the `[transcription]`
  section (and restart) to turn transcription off completely; `poph doctor` warns while it is absent or the
  key variable is unset.
- Cost and result are recorded per audio (`transcription_text`, `transcription_language`,
  `transcription_model`, `transcription_cost_micros`); the transcript is deleted together with its message by
  retention. Audio over `max_seconds` (rounded seconds) never calls the provider.

## 14. Details of the contract and of the limits

The per-organisation slots are acquired before the global slot; an organisation that exhausts its limit does
not reserve global slots while it waits. The slots are released when the stream ends, is cancelled or is
dropped. Cancellation does not count as a failure in the metrics.

The SSE reader accumulates bytes until each line is complete, including when a UTF-8 character is split across
parts. When the body ends, it delivers one last `data:` line even without a line break. The `Debug` of the
message parts prints neither customer text nor image bytes. The extra certificate root available in the tests
does not switch off the verification of name, validity or chain.
