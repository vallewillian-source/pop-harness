# Model providers in POP Harness

How to point the Harness at a model service that speaks the OpenAI protocol and how to live with more than
one provider. Every path, field and name below was checked in the code on 24/11/2026 (commit `9b518e6`);
the reference configuration is in [`configuration.md`](../reference/configuration.md).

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

## 2. What the client already speaks

`OpenAiCompatibleClient` already implements the OpenAI-compatible protocol. For a new endpoint that speaks
that same protocol, **there is no need to write another client**: configuring the address, the name of the key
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
`tool_calls`/`function_call`, `length` or other) into the `End` event.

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
(`deny.toml` forbids it). Because that feature compiles C code, the workstation's aarch64 `cargo check` does
not cover this crate: the ARM check is the build on the ARM64 test machine.

## 3. Two ways to use a new endpoint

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
turn engine has the knowledge base), `handoff.native_tool` (the turn engine is built; the engine registers
the `transferir` tool unconditionally next to the closing tool whenever it exists) and `contacts.available`
(the instance serves the contacts read and synchronization API).

Use this form when you need more than one provider at the same time, with different keys, models or limits per
agent. The rolling summary stays on the default provider (decision taken in PV-02); the per-agent choice
applies to the turn.

### Local endpoints

Ollama (`url_base = "http://127.0.0.1:11434/v1"`, with a model pulled locally) and LM Studio
(`url_base = "http://127.0.0.1:1234/v1"`) serve an OpenAI-compatible endpoint on the local machine. Use the
same `[llm]` block with `provider = "openai_compativel"`, the local address and the name of a pulled or loaded
model; `LLM_API_KEY` may hold any non-empty value, since the local servers ignore the header. The endpoint
must support streaming and tool calls.

## 4. Rules that belong to the gateway, not to the contract

`llm.model_turn_refusal` (default `true`) is a rule for gateways that reject a request whose last message is
from the model. It was observed on `antigravity2api`, which answered HTTP 400 with "Requests ending with a
model turn are not supported". With `true`, `validate_request` (`crates/poph-core/src/llm/provider.rs`)
refuses before sending a request whose last message is from the model, and the error mentions the option. In
a provider or gateway that accepts that format, set `false` in `[llm]` or in the provider block: the client
sends the request normally.

The other checks of `validate_request` apply to any provider: a request without a message, a tool without a name
or with a repeated name, an image type outside the four accepted ones and an empty image.

## 5. How to prove it without spending a key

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

## 6. Common errors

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

## 7. Speech-to-text provider (`[transcription]`)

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

## 8. Details of the contract and of the limits

The per-organisation slots are acquired before the global slot; an organisation that exhausts its limit does
not reserve global slots while it waits. The slots are released when the stream ends, is cancelled or is
dropped. Cancellation does not count as a failure in the metrics.

The SSE reader accumulates bytes until each line is complete, including when a UTF-8 character is split across
parts. When the body ends, it delivers one last `data:` line even without a line break. The `Debug` of the
message parts prints neither customer text nor image bytes. The extra certificate root available in the tests
does not switch off the verification of name, validity or chain.
