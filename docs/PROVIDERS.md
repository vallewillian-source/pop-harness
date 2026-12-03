# Model providers in POP Harness

> **English copy.** Text the product prints (UI labels, CLI output, log lines, error messages and prompts) is
> shown here in English translation; identifiers, commands, routes, configuration keys, metrics and test names
> are kept literally as published. The classes of retained Portuguese are listed in `AUDIT_REPORT.md`.

How to point the Harness at a model service that speaks the OpenAI protocol and how to live with more than
one provider. Every path, field and name below was checked in the code on 24/11/2026 (commit `9b518e6`);
the reference configuration is in [`CONFIGURATION.md`](CONFIGURATION.md).

## 1. The contract of a provider

The contract is the `LlmProvider` trait, in `crates/poph-core/src/llm/provedor.rs`. It has one method:

```rust
fn stream<'a>(&'a self, pedido: Pedido) -> BoxFuture<'a, Result<FluxoLlm, ErroLlm>>;
```

`FluxoLlm` is a stream of `Result<EventoLlm, ErroLlm>`. The events, defined in
`crates/poph-core/src/llm/tipos.rs`, are four: `Texto` (a piece of the answer), `Ferramenta` (a complete call,
delivered only when the arguments arrive whole), `Uso` (input and output tokens, once, before the end) and
`Fim` (with the reason: completed, tools, token limit or other). The consumer may stop whenever it wants:
dropping the stream cancels the call.

The turn engine (`crates/poph-agent/src/turno/mod.rs`) and the rolling summary
(`crates/poph-agent/src/resumo.rs`) depend only on that trait, never on the concrete client. Today there are
two implementations: `OpenAiCompatibleClient` (`crates/poph-core/src/llm/openai.rs`, the real one) and
`ProvedorFake` (`crates/poph-core/src/llm/fake.rs`, deterministic, used in the tests). A new implementation
enters through the same contract, without changing the engine.

## 2. What the client already speaks

`OpenAiCompatibleClient` already implements the OpenAI-compatible protocol. For a new endpoint that speaks
that same protocol, **there is no need to write another client**: configuring the address, the name of the key
variable and the model is enough.

**Sending** — `POST {url_base}/chat/completions`, body built in `montar_corpo`
(`crates/poph-core/src/llm/openai.rs`):

- headers `Authorization: Bearer <chave>` and `Content-Type: application/json`;
- body with `model`, `stream: true`, `temperature`, `max_tokens`, `messages` and, when there are tools,
  `tools`;
- messages in the `system`, `user`, `assistant` (with `tool_calls`) and `tool` (with `tool_call_id`) roles;
- image in the user message as `data:<mime>;base64,...`; the accepted mimes are `image/jpeg`, `image/png`,
  `image/gif` and `image/webp` (`MIMES_IMAGEM` in `provedor.rs`).

**Response** — SSE stream (`data:` events and the `[DONE]` marker). The client reads
`choices[0].delta.content` as text, assembles `tool_calls` by index (id, name and arguments in pieces), reads
`usage` (`prompt_tokens` and `completion_tokens`) and translates `finish_reason` (`stop`,
`tool_calls`/`function_call`, `length` or other) into the `Fim` event.

**Client behaviour** — accepts `http://` and `https://` (TLS with rustls and the system roots); retries only
on 429, 5xx or a connection failure **before** the first byte of the response, with a wait that doubles on
each attempt up to 30 s; the timeout applies per attempt and is not retried; a TLS failure and a 4xx error are
final; the key does not appear in a log, error or `Debug` and is replaced by `[oculto]` if the provider echoes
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
provedor = "openai_compativel"
url_base = "https://api.exemplo.com/v1"
chave_env = "MINHA_CHAVE_LLM"
modelo = "meu-modelo"
```

`llm.provedor` accepts `openai_compativel` and `antigravity2api` (`provedor_llm_aceito`, in
`crates/poph-types/src/config.rs`): both names use the **same** client, with no different behaviour.
`url_base` must start with `http://` or `https://`. `chave_env` is the **name of the environment variable**
that holds the key — the value never goes into the configuration file. The other fields of the block
(`recusa_turno_modelo`, `timeout_segundos`, `retentativas`, `simultaneos`, `temperatura`, `max_tokens_saida`)
follow the table in `CONFIGURATION.md`.

Use this form when every agent in the instance should talk to the same endpoint, or to swap the default
gateway. There is no per-agent choice: all of them fall into that client.

### (b) Several providers — `[provedores.<nome>]` blocks

```toml
[llm]
modelo = "gemini-3.8-flash-tiered"
chave_env = "ANTIGRAVITY_API_KEY"

[provedores.openai-forte]
url_base = "https://api.exemplo.com/v1"
chave_env = "CHAVE_DO_FORTE"
modelo = "gpt-de-exemplo"
simultaneos = 4
```

The provider name (`openai-forte` in the example) may only contain lowercase letters, digits, `-` and `_`, and
may not be `openai_compativel` or `antigravity2api`: those two are protocol names, reserved. Every field of
the block is optional; whatever is omitted is inherited from `[llm]` (`ProvedorConfig::efetivo`, in
`crates/poph-types/src/config.rs`). If `url_base` or `chave_env` are empty at both levels, validation refuses
with the provider name in the message.

Each agent chooses the provider through the `provider` field: `--provider <nome>` in the CLI, `provider` in the
API (stored in the database as `provedor`). Empty, `openai_compativel` or `antigravity2api` fall into the
default provider of `[llm]` — that is how agents already stored kept working without a migration. A name
declared in `[provedores]` uses that client, that model and its own cap of simultaneous calls (`simultaneos`).

Use this form when you need more than one provider at the same time, with different keys, models or limits per
agent. The rolling summary stays on the default provider (decision taken in PV-02); the per-agent choice
applies to the turn.

## 4. Rules that belong to the gateway, not to the contract

`llm.recusa_turno_modelo` (default `true`) was born from an HTTP 400 answer from `antigravity2api`:
"Requests ending with a model turn are not supported". With `true`, `validar_pedido`
(`crates/poph-core/src/llm/provedor.rs`) refuses before sending a request whose last message is from the
model, and the error mentions the option. In a provider that accepts that format, set `false` in `[llm]` or in
the provider block: the client sends the request normally.

The other checks of `validar_pedido` apply to any provider: a request without a message, a tool without a name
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

- **Reserved or invalid name in `[provedores]`** — `openai_compativel` and `antigravity2api` are refused ("it is a protocol name and cannot be used as a provider name"); a name with an uppercase letter, a space or
  another character is refused ("use lowercase letters, digits, `-` and `_`").
- **Key variable missing** — on startup the warning appears
  ``[aviso] provedor `nome` without variable X in the environment: agents pointing at it do not answer``; the
  provider does not enter the registry and its agents fail with ``provider `name` does not exist in this instance;
  use empty (the [llm] default) or one from [provedores]: ...``. Without the key of the **default** provider,
  `poph serve` keeps the turn off (the messages stay in the queue) and `poph chat` refuses to open.
- **Unknown `provider` in the agent** — refused before writing by the CLI (`--provider: ...`) and by the API
  (validation of the `provider` field), with the list of the available providers.
- **Address outside the protocol** — a `url_base` that does not start with `http://` or `https://` is refused
  by the client ("the provider address must start with http:// or https://").
- **Invalid `chave_env`** — empty, with a space or not starting with a letter/`_` is refused in the
  configuration validation.
- **`poph doctor`** shows one `provedor <nome>` line per configured provider (address, simultaneous calls and
  the situation of the key variable) and a `provedor dos agentes` warning when there are agents pointing at a
  name that does not exist. It is the first place to look when an agent does not answer.

## 7. Details of the contract and of the limits

The per-organisation slots are acquired before the global slot; an organisation that exhausts its limit does
not reserve global slots while it waits. The slots are released when the stream ends, is cancelled or is
dropped. Cancellation does not count as a failure in the metrics.

The SSE reader accumulates bytes until each line is complete, including when a UTF-8 character is split across
parts. When the body ends, it delivers one last `data:` line even without a line break. The `Debug` of the
message parts prints neither customer text nor image bytes. The extra certificate root available in the tests
does not switch off the verification of name, validity or chain.
