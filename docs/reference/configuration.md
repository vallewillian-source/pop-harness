# POP Harness: configuration, logs and `poph doctor`

Delivered in HR-06. Defaults marked as **proposal** were chosen at this stage and can be calibrated; the others come
from the PRD (§7.4, §8.4, §10, §15) or from POP Atende.

## Precedence

From weakest to strongest: **default < TOML file < environment variable**. In managed mode
(`poph serve --managed`) the saved model settings in `managed.json` are a saved layer for the default `[llm]`
endpoint, resolved per field as **default < saved < TOML file < environment variable**: a `llm.url_base` or
`llm.model` absent from the file and the environment is filled from the saved settings, while a value present
in the file or environment wins and is reported as read-only. The file and environment are still validated as
a configuration, except that an incomplete `llm.url_base`/`llm.model` pair is completed from the saved layer
before the combined endpoint is validated.

File, in search order:
1. `--config <file>` (applies to any command);
2. the `POPH_CONFIG` variable;
3. `poph.toml` in the current folder, if it exists.

Without a file, the defaults and the environment apply. A file that was requested and does not exist is an error.
The cluster resolver returns its candidate path even before the file exists, so reload knows where to look.

The loader flattens the file into individual key paths and overlays them on the defaults before applying the
environment. An empty table supplies no values. If the merged table fails to deserialize, the loader tries each
source value in isolation against the defaults and reports the first failure with its origin and key. Domain
validation runs after deserialization.

## Configuration errors

Each error says where it came from (the file or the variable) and which key is involved:

- `config.toml: invalid key \`servidor.portaa\`: unknown field ...` (unknown key)
- `config.toml: TOML syntax error: ...` (the message includes line and column)
- `POPH_SERVER_PORT: invalid value (expected an integer)`
- `invalid configuration: field server.port invalid: ...` (range or format rule)

> Note: the messages above are emitted by the code in English.

## TOML file fields

| Key | Default | Rule | Origin |
|---|---|---|---|
| `server.address` | `127.0.0.1` | IP address | proposal |
| `server.port` | `7480` | 1024 to 65535 | proposal |
| `data.directory` | `data` | non-empty path | HR-04 (`.gitignore`) |
| `data.harness_db` / `rag_db` / `blobs` | inside `directory` | optional | PRD §7.1 |
| `data.models` | `models` inside `directory` | folder of the embedding model (`poph model install`) | HR-15 (D-09) |
| `data.avatars` | `avatars` inside `directory` | folder of the cached contact/account pictures, outside `blobs` | AVA-03 |
| `log.level` | `info` | trace, debug, info, warn or error | PRD §15 |
| `log.format` | `readable` | `readable` or `json` | PRD §15 |
| `retention.days` | `30` | `0` = do not delete | PRD §7.4 |
| `limits.simultaneous_turns` | `200` | 1 to 10000 | D-07 |
| `limits.simultaneous_turns_per_org` | `50` | 1 up to the total | **proposal** |
| `limits.rate_per_org_per_minute` | `600` | 1 to 100000 | **proposal** |
| `llm.provider` | `openai_compativel` | `openai_compativel` or `antigravity2api` (legacy name, same client) | PRD §8.4 |
| `llm.url_base` | empty | any endpoint that speaks the OpenAI protocol, http or https; empty together with `llm.model` leaves the instance unconfigured | proposal |
| `llm.key_env` | `LLM_API_KEY` | name of the environment variable holding the key | PV-01 |
| `llm.model_turn_refusal` | `true` | refuse a request ending on a model turn (the gateway answers HTTP 400) | PV-01 |
| `llm.model` | empty | non-empty when `llm.url_base` is set; empty together with `llm.url_base` leaves the instance unconfigured | PRD D6 |
| `llm.timeout_seconds` | `150` | 1 to 600 | POP Atende (`ANTIGRAVITY_TIMEOUT_SECONDS`) |
| `llm.retries` | `2` | 0 to 5, only on transient errors | POP Atende (`LLM_RATE_LIMIT_RETRIES`) |
| `llm.simultaneous` | `32` | 1 to 1000 | **proposal** |
| `llm.temperature` | `0.0` | 0 to 2 | POP Atende (`LLMService` default) |
| `llm.max_output_tokens` | `4096` | 1 to 131072 | POP Atende (`AGENT_MAX_OUTPUT_TOKENS`) |
| `[providers.<name>]` | empty | named provider an agent's `provider` field can choose; the name is `[a-z0-9_-]` and cannot be `openai_compativel` or `antigravity2api` | PV-02 |
| `providers.<name>.url_base` | from `[llm]` | any endpoint that speaks the OpenAI protocol, http or https | PV-02 |
| `providers.<name>.key_env` | from `[llm]` | name of the environment variable holding the key; without it the provider is not registered and the log warns at startup | PV-02 |
| `providers.<name>.provider` / `model_turn_refusal` / `model` / `timeout_seconds` / `retries` / `simultaneous` / `temperature` / `max_output_tokens` | from `[llm]` | same rules as the `[llm]` key of the same name; `simultaneous` is that provider's own concurrency cap | PV-02 |
| `jev.active` | `false` | turns Jev on; only after measurement (PRD §10) | PRD §10 |
| `jev.url_base` | `https://api.typesafe.ai` | http or https | POP Atende (`TYPESAFE_BASE_URL`) |
| `jev.model` | `jev-latest` | non-empty | POP Atende (`JEV_MODEL`) |
| `jev.timeout_seconds` | `8` | 1 to 60 | PRD §8.5 |
| `jev.retries` | `1` | 0 to 3, only on 429 or 5xx | PRD §8.5 |
| `jev.gates.g1`, `g3` … `g9` | g3, g5, g8 and g9 `true`; the others `false` | turns each gate on; installation default: g3, g5 and g8 since 20/11/2026, g9 per the flows PRD §9. There is no G2; a stored `g2` key is ignored | PRD §10, `docs/concepts/jev.md`, flows PRD §9 |
| `[evolution] url_base` | absent | section exists = WhatsApp integration configured | POP Atende |
| `[evolution] webhook_base_url` | absent | optional; absolute `http://` or `https://` URL with a host, no whitespace, query, fragment or user information (a trailing path is allowed; a bad port is refused); absent = pairing works, responses carry `inbound: "not_configured"` and no webhook is registered. The callback path is `/webhook/evolution/{org}/{instance}` | WA-02 |
| `[evolution] inbound` | `webhook` | `webhook` or `websocket`; in `webhook` mode Evolution calls poph back over HTTP at `webhook_base_url`, and in `websocket` mode poph opens an outbound WebSocket to Evolution and receives the events over it. Absent keeps `webhook`; a present `webhook_base_url` is accepted and ignored in `websocket` mode | EWS-01 |
| `[evolution.websocket] catchup_max_lookback_secs` | `21600` | 60 to 604800; oldest inbound message recovered after a reconnect; an absent section or key keeps the default | EWS-01 |
| `[evolution.websocket] catchup_overlap_secs` | `120` | 0 to 3600 and strictly less than `catchup_max_lookback_secs` | EWS-01 |
| `[evolution.websocket] reconnect_max_backoff_secs` | `30` | 1 to 600; cap of the reconnect backoff in `websocket` mode | EWS-01 |
| `[evolution.websocket] catchup_interval_secs` | `600` | 60 to 86400; interval of the periodic gap-recovery pass in `websocket` mode | EWS-01 |
| `[[plugins.integrations]] kind` / `program` | none | `kind` unique and non-empty; `program` is the plugin's local path | HR-44c |
| `[[plugins.integrations]] arguments` | `[]` | process arguments; **never** a secret (it shows up in `ps`) | HR-44c |
| `[matrix] enabled` | `false` | turns the Matrix module on; section absent or `false` = module off (none of it loads) | MX-07 |
| `matrix.homeserver_url` | — | base address of the Synapse client API (`http://` or `https://`); checked only with the module on | MX-07 |
| `matrix.server_name` | — | domain of the Matrix ids, as in the Synapse `server_name` (e.g. `matrix-dev.local`, `localhost:18008`) | MX-07 |
| `matrix.prefix` | `ph` | prefix for virtual users, aliases and `sender_localpart`: `[a-z0-9]{1,12}` | MX-07 |
| `matrix.concurrency` | `8` | rooms mirrored in parallel; 1 to 64 | MX-07 |
| `matrix.interval_ms` | `500` | wait between cursor reads; 50 to 60000 ms | MX-07 |
| `matrix.agent_power` | `50` | power level of the agent's ghost in the room; 0 to 100 | MX-07 |
| `matrix.attachment_retention_days` | `4` | days media is kept in Synapse (phase 2); 1 to 365 | MX-07 |
| `flows.active` | `true` | turns the flow engine on: the G9, the prompt, the tools and the effects stop when `false`; Cases keep being created and closed | FX-26, flows PRD §9 |
| `flows.max_flows_per_org` | `100` | published flows per org; 1 to 10000 | flows PRD §9 |
| `flows.max_source_bytes` | `32768` | size of a flow script, in bytes; 1024 to 1048576 | flows PRD §9 |
| `flows.max_nodes` | `60` | steps, decisions and ends per flow; 1 to 60 (the compiler does not accept more) | flows PRD §9 |
| `flows.max_data_bytes` | `65536` | size of an execution's `data_json`, in bytes; 1024 to 10485760 | flows PRD §9 |
| `flows.max_rule_ticks` | `10000` | steps of one rule evaluation before it is cut off; 100 to 1000000 | flows PRD §9 |
| `flows.max_rule_heap` | `1048576` | memory of one rule evaluation, in bytes (1 MiB); 65536 to 67108864 | flows PRD §9 |
| `flows.max_decision_jumps` | `10` | decisions one pass goes through before it fails; 1 to 100 | flows PRD §9 |
| `flows.revision_cache_mb` | `16` | RAM cap of compiled flow revisions, in MB; `0` keeps none (each use recompiles); 0 to 4096 | flows PRD §9, FX-19 |
| `ui.product_name` | `POP Harness` | non-empty, up to 120 characters | HUI-01 |
| `ui.logo_url` | empty | empty or absolute `http(s)` URL; rendered under the Console CSP | HUI-01 |
| `ui.login_url` | empty | empty (built-in login) or absolute `http(s)` URL of the external login | HUI-01 |
| `ui.return_param` | `return_to` | query parameter that carries the Console return URL | HUI-01 |
| `ui.token_param` | `token` | URL fragment parameter that carries the returned token | HUI-01 |
| `ui.help.text` | empty | text of the Help support card, up to 120 characters | HUI-01 |
| `ui.help.url` | empty | empty or absolute `http(s)` URL; when set, the support card becomes an external link | HUI-01 |
| `ui.theme.<token>` | empty | SofaUI token name to hex colour; allowlist and colour forms below | HUI-01 |
| `ui.links[].label` | — | non-empty, up to 80 characters; product text, not translated | HUI-01 |
| `ui.links[].url` | — | absolute `http(s)` URL | HUI-01 |
| `ui.default_locale` | empty | empty (unset), `pt-BR` or `en-US`; any other value fails validation | HUI-01 |
| `update_check.enabled` | `true`, except off by default when `auth.pop_auth = true` | turns the daily public release check on or off; an explicit value wins over the account-login default | LD-0.7 |
| `media.max_file_bytes` | `104857600` | per-file limit of conversation media, in bytes (100 MiB); 1 to 104857600 | ARQ-02 |
| `transcription.url_base` | — (section absent = disabled) | base URL of the speech-to-text provider; the client posts to `<url_base>/audio/transcriptions` | MID-05 |
| `transcription.key_env` | `OPENROUTER_API_KEY` | name of the environment variable holding the provider key (never the key itself) | MID-05 |
| `transcription.model` | `openai/whisper-large-v3-turbo` | speech-to-text model name sent to the provider | MID-05 |
| `transcription.max_seconds` | `120` | audio up to this many seconds (rounded: `round(duration_ms/1000) <= max_seconds`) is transcribed; longer audio is kept and played without a provider call; 1 to 600 | MID-05 |
| `transcription.language` | empty | provider language hint; empty means automatic detection | MID-05 |
| `transcription.zero_data_retention` | `true` | when true, only zero-data-retention providers are used; the request carries `provider.zdr = true` | MID-05 |
| `media.backend` | `disk` | `disk` (the local copy is the store) or `s3`; with `s3` the `[media.s3]` section is required | ARQ-02 |
| `media.s3.endpoint` | `http://127.0.0.1:9000` | `http(s)` base URL without path, query, fragment or user information | ARQ-02 |
| `media.s3.region` | `us-east-1` | non-empty region used in the SigV4 signature | ARQ-02 |
| `media.s3.bucket` | `pop-harness-media` | non-empty bucket name; the bucket stays private | ARQ-02 |
| `media.s3.prefix` | empty | optional key prefix without a leading slash; end it with `/` to keep the `orgs/` namespace | ARQ-02 |
| `media.s3.path_style` | `true` | path-style addressing (MinIO and most S3-compatible stores) | ARQ-02 |
| `media.s3.access_key_env` | `POPH_MEDIA_S3_ACCESS_KEY` | name of an environment variable (not the key) | ARQ-02 |
| `media.s3.secret_key_env` | `POPH_MEDIA_S3_SECRET_KEY` | name of an environment variable (not the secret) | ARQ-02 |
| `mcp.enabled` | `true` | mounts `POST /mcp` when true; `false` answers `404` on `POST /mcp` and keeps the protected resource metadata routes available | D13 |
| `mcp.public_base_url` | empty | absolute `http(s)` base URL without user information, query or fragment; when set it is authoritative for the PRM `resource`, the `WWW-Authenticate` challenge and the trusted origin. Empty: URLs use the validated `Host` only when its host is trusted (`127.0.0.1`, `localhost`, `[::1]`, or a host of `mcp.allowed_origins`); `X-Forwarded-*` headers are never trusted | R4 |
| `mcp.allowed_origins` | `[]` | browser origins allowed on `/mcp` besides the trusted origin (`public_base_url` when set, otherwise the trusted `Host`); each entry is an `http(s)` origin (`scheme://host[:port]`) and its host is also accepted as `Host`. A syntactically valid untrusted `Host` answers `403` and a malformed `Host` answers `400` on `POST`/`GET`/`DELETE /mcp` and both protected-resource metadata routes | R4 |
| `mcp.rate_limit_per_minute` | `120` | per-(actor, organization) token bucket for every tool call; 1 to 100000 | D12 |
| `mcp.write_rate_limit_per_minute` | `30` | per-(actor, organization) token bucket for write, destructive and external tool calls; 1 to 100000 | D12 |
| `mcp.max_result_chars` | `24000` | text result truncation limit in characters; 1024 to 10000000 | D10 |
| `mcp.max_inline_bytes` | `1048576` | largest binary result inlined in a tool result, in bytes; 1024 to 104857600 | D10 |
| `mcp.max_upload_bytes` | `10485760` | largest base64 upload accepted by a tool, in bytes; 1024 to 104857600 and never above `media.max_file_bytes` | E18 |
| `documents.public_base_url` | empty | absolute `http(s)` base URL without user information, query or fragment; it is the public address of the app used to build `<base>/d/<code>` links. Empty keeps the instance valid; the delivery fails with a clear reason instead of emitting a broken link. A trailing slash is ignored when the URL is built | DOC-VAR-14 |
| `documents.link_ttl_days` | `7` | validity of a public document link, in days; 1 to 30 | DOC-VAR-14 |

An agent chooses a named provider with its `provider` field (`--provider` in the CLI, `provider` in the API);
empty, `openai_compativel` or `antigravity2api` use the `[llm]` default. The provider contract, both ways of
configuring an endpoint, the gateway-specific rules and how to test without a real key are in
[`model-providers.md`](../guides/model-providers.md).

The plugin program is a **local path on the server** (it never comes from a request). With it, the server discovers
the manifest of each `kind` — starting the plugin once and keeping the result in memory — and validates the
integration configuration. Without the declaration, an integration `config_json` is refused with
`422 manifest_unavailable` (the message code stays as it is) and the manifest route answers `404`.

### Site conversation settings

`[site_chat]` configures the administrative routes for trusted website adapters. The
`max_text_bytes` limit defaults to 16384 and accepts 1–262144 UTF-8 bytes. The `allowed_tools`
list defaults to empty. It accepts `consultar_base`, `buscar_produto`, `cart_add_item`,
`cart_remove_item`, `cart_summary`, `cart_clear` and `register_lead`. Agents with any enabled tool missing from
this list are refused. The setting is server-side and requires no additional credential.
See [Site conversations](api.md#site-conversations) for the HTTP contract.

### Adapter conversation settings

`[adapter_chat]` configures the administrative routes for trusted e-mail and bot adapters. The
`max_text_bytes` limit defaults to 16384 and accepts 1–262144 UTF-8 bytes. It applies to each message
written by the adapter. The setting is server-side and requires no additional credential.
See [Adapter conversations](api.md#adapter-conversations) for the HTTP contract.

### Public document links (`[documents]`)

`[documents]` configures the public link used when a channel cannot receive the file itself. The link has the
form `<public_base_url>/d/<code>`, where `<code>` is a random 256-bit value and only its SHA-256 hash is kept
in `document_links`. The section is optional: an installation without it stays valid, and an empty
`public_base_url` makes link delivery fail with a clear reason in DOC-VAR-17 instead of emitting a broken
link; the public route still serves tokens that already exist. An invalid base URL is refused at startup by
validation (`documents.public_base_url`). `link_ttl_days` sets the validity in days (default 7, 1 to 30). The
two keys are file-only and have no environment variable override.

The public route `GET /d/{token}` is described in
[Public document link](api.md#public-document-link-get-dtoken). The server reads the stored PDF from the local
blob or from the S3 media store on every access and never keeps the file in a server-side cache. Accesses are
limited per source origin (the client IP, or the last valid `X-Forwarded-For` address when the peer is a
private proxy), 60 per minute.

### Contact avatars

`[avatars]` controls the contact and account picture cache used by WhatsApp conversations. Inbound picture reads
need `[evolution].url_base` and `EVOLUTION_API_KEY`; without them the cache stays empty and the routes answer
`404 avatar_unavailable`. The settings are server-side and require no additional credential.

| Key | Default | Rule |
|---|---|---|
| `enabled` | `true` | turns the refresh worker, sweep and triggers on or off |
| `max_age_days` | `20` | hard validity in days; clamped to 1–20 (20 is the maximum) |
| `refresh_after_days` | `14` | soft refresh window in days; must be lower than `max_age_days` (clamped to at most `max_age_days - 1`) |
| `absent_days` | `3` | how long a "no picture" answer is remembered; clamped to at most 20 |
| `max_bytes` | `262144` | maximum download size in bytes (256 KiB); positive |
| `download_hosts` | `["pps.whatsapp.net"]` | non-empty list of lowercase host names without scheme, port or path; one entry per allowed CDN host |
| `require_https` | `true` | when `false`, plain `http` downloads are allowed and a warning is logged at startup |
| `per_org_entries` | `5000` | maximum cached entries per organization; positive |
| `per_org_bytes` | `268435456` | maximum cached bytes per organization (256 MiB); positive |
| `total_bytes` | `1073741824` | maximum cached bytes across the instance (1 GiB); positive |
| `concurrency` | `2` | global simultaneous refreshes; positive |
| `per_integration_per_minute` | `20` | refresh token bucket per integration and minute; positive |
| `per_integration_per_day` | `500` | refresh token bucket per integration and day; positive |

A downloaded URL must pass the host allowlist and the URL policy: `https` unless `require_https = false`, no user
information, no explicit port and no IP-literal host (even when that literal is listed in `download_hosts`), no
redirects, a 10 s timeout and at most `max_bytes` bytes. JPEG, PNG and WebP are validated by content and header
dimensions (≤ 1024 × 1024). The detected MIME type is stored, never the CDN header. The refresh rules, failure
backoff and 14/20-day windows are in
[`whatsapp-evolution.md`](../guides/whatsapp-evolution.md#contact-and-account-avatars); the storage table is in
[`data.md`](data.md), and the sweep/purge in [`retention.md`](../concepts/retention.md#contact-avatars-and-the-cache).

The isolated simulator uses a loopback-only test configuration: `download_hosts = ["127.0.0.1", "localhost4"]`,
`require_https = false`, higher `per_integration_per_minute`/`per_integration_per_day` for seeding and a private
network namespace with a port 80 forwarder, because IP-literal URLs and explicit ports are refused. Those values
belong only to the temporary test configuration; the defaults above are the product defaults.

### Internal HTTP tools

Declare a tool under `[http_tools."<organization UUID>".<tool name>]` in the server's `poph.toml`.
The agent must enable the same name in its structured instructions. Names must match
`^[a-z][a-z0-9_]{2,40}$`. Built-in tool names and variants of `register_lead` are reserved.
The exact name `register_lead` remains available as an HTTP tool, including on the site when explicitly
allowed by `[site_chat].allowed_tools`. Other HTTP tools are available only outside site conversations.

~~~toml
[http_tools."0199a11d-2000-7000-8000-000000000001".register_lead]
url = "https://site-service.internal/internal/leads"
method = "POST"
authorization_env = "POPH_HTTP_TOOL_SITE_LEADS_AUTHORIZATION"
description = "Records the visitor's interest with the consent confirmed."
parameters = { type = "object", properties = { consent = { type = "boolean" } }, required = ["consent"] }
response_fields = { ok = "/ok", status = "/status" }
~~~

Set the named environment variable to the complete `Authorization` header value, such as
`Bearer <org service token>`. Use an organization-scoped credential, provisioned by the receiving
service. The destination and schema are trusted server configuration. Supported methods are
`POST`, `PUT`, `PATCH`, `GET` and `DELETE`. Each sends a JSON body. The
`timeout_ms` setting defaults to 5000 and accepts 1–60000. Redirects, proxies and automatic
HTTP retries are disabled.

The request carries `Idempotency-Key: <turn_id>:<call_id>`. The body has `context` with
`org_id`, `agent_id`, `conversation_id`, `turn_id` and `message_id`, plus the original
provider `call_id` and a separate `arguments` object from the model. In an adapter
conversation, `turn_id` is the adapter turn id returned by
`POST /admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns`, so it is stable across a
retry or a restart. In site, WhatsApp and console turns it is the engine turn id. The receiving service
resolves the organization from the credential and verifies the supplied context. Treat
`arguments` as untrusted input. The message ID identifies the message that triggered the turn.

The tool returns the selected response fields as JSON. Each configured field maps to a JSON Pointer
in the service response. Missing fields are omitted. The turn history records the call and a bounded
summary of the selected fields, with values redacted for keys such as `token` and `password`.
Select fields suitable for storage in the turn history. For `register_lead`, the result remains omitted.
HTTP arguments are omitted for all HTTP tools. A non-success status, timeout, malformed
response or response with no selected fields returns a stable tool error and lets the model
finish the turn. JSON responses may be up to 64 KiB.

Within the same turn, an identical call ID and arguments replay the recorded outcome.
Changing the arguments under that ID returns a conflict. The receiving service must enforce
durable uniqueness for the same turn and call ID, including when a request reaches it and the
Harness times out waiting for the response.

Set `terminal = true` on a tool that must run at most once per conversation, such as a
transfer to a department. After a successful call the tool is not offered in the following
rounds of the turn, and a later turn of the same conversation leaves it out of the offer. If
the model calls it anyway, the Harness sends no HTTP request: the tool result is the earlier
recorded result prefixed by `already done earlier in this conversation; reuse this result and
do not publish a new reference:`, and the call is recorded as refused with the reason
`already_done`. A call that did not execute does not make the tool terminal.

A successful terminal call also ends the turn: the model gets one last round with no tools
offered, so it writes the reply to the customer with the result, and then the conversation
moves to `transferred` with the department from the agent's `handoff_department`. The audit
entry names the tool as the origin. The turn is the last one the agent answers in that
conversation; later messages are recorded and skipped, as after the internal transfer, until
someone reopens the conversation.

### Flow effect HTTP delivery

Flow effects that go to an external service are declared per organization under
`[http_effects."<organization UUID>".<effect kind>]`. The only kind delivered today is
`sync_calendar`, which sends the calendar effect of a Case to the calendar service configured for the
organization: the private **pop-calendar** service is the current target and a deployment may still
configure the legacy service. The kind `schedule_transition` is accepted in this section, but it has
no producer and no delivery yet (PA-138b). Any other kind is a configuration error.

In the dev stack, pop-calendar listens at `http://127.0.0.1:8094/v1/effects` and expects
`Authorization: Bearer <per-organization ingress secret>`.

~~~toml
[http_effects."0199a11d-2000-7000-8000-000000000001".sync_calendar]
url = "http://127.0.0.1:8094/v1/effects"
authorization_env = "POPH_HTTP_EFFECT_CALENDAR_AUTHORIZATION"
timeout_ms = 5000
~~~

Legacy target. The example below is the legacy endpoint, kept for a deployment that still configures it;
pop-calendar is the current target.

~~~toml
[http_effects."0199a11d-2000-7000-8000-000000000001".sync_calendar]
url = "https://pop-api-cases.internal/internal/v1/cases/calendar-effects"
authorization_env = "POPH_HTTP_EFFECT_CALENDAR_AUTHORIZATION"
timeout_ms = 5000
~~~

`url` must start with `http://` or `https://`. Redirects, proxies and automatic HTTP retries are
disabled: the effect worker owns the retries. `timeout_ms` defaults to 5000 and accepts 1–60000.
`authorization_env` must start with `POPH_HTTP_EFFECT_` and names an environment variable that
holds the complete `Authorization` header value, such as `Bearer <service token>`. The value is read
at startup and never written to the configuration file, logs or the effect row.

A missing organization, a missing kind or a missing credential is not a failure: the effect stays
`pending` and is checked again later, without consuming an attempt. A variable that is set but
not a valid header value stops the server at startup. An unknown kind, a bad URL or a bad
`timeout_ms` stops the configuration at startup, with the field named in the error.

Every request is a `POST` with `Idempotency-Key` set to the effect ID, `Content-Type:
application/json` and a body of at most 16 KiB. See [flows-and-cases.md](../concepts/flows-and-cases.md#4-effects) for the body
and the status mapping. When the target is pop-calendar, it reads the Harness context through
`GET /v1/internal/calendars/context/{case_id}?effect_id=…` and `GET /v1/internal/calendars/agents`,
both behind the service scope `poph:calendar-context` (see
[api.md](api.md#calendar-context-for-the-private-calendar-service-cal-01)).

### Console customization (`[ui]`)

`[ui]` dresses the Console for the installation. Without the section, the Console behaves exactly as it does
today. The values are resolved when the process starts, so a change to `poph.toml` requires restarting
`poph serve`. `GET /admin/v1/ui-config` publishes the resolved values without a token, and the Console reads
them when it loads. The effect of each key on the screen is in [`console.md`](console.md#runtime-configuration).

- `product_name` is the name of the product in the Console; it cannot be empty and holds up to 120 characters.
- `logo_url` is empty or an absolute `http(s)` URL. The Console renders it under its CSP (`img-src 'self' data:
  https:`), so an `https` origin is the one that loads. Without it the Console uses the POP Harness lockup, seal
  and favicon; with it, the tab icon and the sidebar seal use the bundled square seal of the configured brand.
- `login_url` empty keeps the built-in login screen. Set, it is the absolute `http(s)` URL of the external login and
  starts the handoff described in [`console.md`](console.md#runtime-configuration).
- `return_param` (default `return_to`) is the query parameter that carries the Console return URL, and `token_param`
  (default `token`) is the URL fragment parameter that carries the returned token.
- `help.text` is the text of the Help support card, up to 120 characters. `help.url` is empty or an absolute `http(s)`
  URL; when it is set, the support card becomes an external link.
- `theme` maps a SofaUI token to a hex colour. Only these tokens are accepted: `bg`, `surface`, `surface-raised`,
  `surface-hover`, `line`, `line-strong`, `text-primary`, `text-secondary`, `text-muted`, `accent`, `accent-text`,
  `accent-deep`, `accent-hover`, `success`, `danger`. The colour is written as `#RGB`, `#RRGGBB` or `#RRGGBBAA`.
  A token that is not set keeps the SofaUI default.
- `links` adds external links to the Console. `label` cannot be empty and holds up to 80 characters; `url` is an
  absolute `http(s)` URL.
- `pop_flow` (default `false`) turns on the opt-in POP Flow Console extension. With the flag off the Console
  performs no POP Flow discovery request and renders neither the rail item nor the route. With it on, an
  account-mode session discovers the module manifest, exchanges a Flow-scoped credential for the active
  organization and checks the tenant capability before showing the module. The flag carries no token, no
  remote URL and no module lookup at server boot.
- `pop_flow_section` (optional) places the POP Flow rail item; only `management` is accepted, as with a
  module `section`, and omitted it keeps its default placement. Any other value fails startup validation.
- `pop_flow_label` (optional) is a table by locale (`en-US` and/or `pt-BR`, each value from 1 to 80
  characters) with the POP Flow rail item label. The Console uses the active locale entry, then the
  `en-US` entry, then its own translated default; omitted, the item keeps the translated default. An
  unsupported locale or an empty or overlong value fails startup validation; an invalid value in the
  published configuration is ignored by the Console.
- `modules` (default empty) declares generic Console modules under `[[ui.modules]]`. Each entry carries
  `id` (a slug: lowercase letters, digits and `-`, starting with a letter, up to 64 characters), `route`
  (one slug segment under `/orgs/:orgId/`), `label` (a table by locale; `en-US` is required, `pt-BR` is also
  accepted, and each value holds from 1 to 80 characters), `icon` (a SofaUI icon name in kebab case without
  the `Icon` prefix, such as `grid` or `bar-chart`), `assets` (a `/_<slug>/` prefix), `api` (a
  `/v1/<slug>/` prefix), `credential` (only `session` is accepted; omitted, it defaults to `session`) and
  the optional `section` (only `management` is accepted; it places the rail item in the Management group,
  and when omitted the item keeps its default placement after the built-in items).
  Startup validation refuses duplicate module ids or routes, a route that is a built-in Console segment
  (any segment the built-in screens already serve under `/orgs/:orgId/`), a prefix that overlaps a
  Harness-owned one (`/v1/orgs`, `/v1/auth`, `/v1/internal`, `/v1/ui`, `/admin`, `/v1/pop-flow` or
  `/_pop-flow/`), prefixes that overlap between entries, a label without `en-US`, a bad slug, an icon that
  is not a SofaUI icon name, any credential other than `session` and any section other than `management`.
  The resolved entries are published by
  `GET /admin/v1/ui-config` as `modules`; with none configured, that response and the serialized
  configuration are exactly as before. The Console parses the same rules and drops an invalid entry with a
  console warning, keeping the valid ones.
- `default_locale` (default empty) is the Console default locale published by `ui-config`: empty leaves the
  choice to the Console, `pt-BR` or `en-US` set the installation default. Any other value fails configuration
  validation at startup. The Console resolves its language in this order: the explicit choice stored under
  `poph-console.locale` (written only by the language toggle), then this server default, then the first browser
  language starting with `pt` (which becomes `pt-BR`) or `en` (which becomes `en-US`), then `en-US`. At boot the
  Console shows the stored or browser choice first and applies the server default when `ui-config` arrives, unless
  an explicit choice exists. Automatic values are never written to storage, so no `poph-console.locale` entry
  appears before the person uses the toggle. An invalid server value is ignored.

The strings are product text: they are rendered verbatim and are not part of the Console translation catalogue.

### Conversation media (`[media]` and `[media.s3]`)

Conversation files (Console uploads and inbound WhatsApp media) use one per-file limit and an optional
S3/MinIO store. The defaults keep the local disk copy as the store:

```toml
[media]
max_file_bytes = 104857600         # per file; 1 ..= 104857600 (default 100 MiB)
backend = "disk"                   # "disk" (default) or "s3"

[media.s3]                         # required when backend = "s3"
endpoint = "http://127.0.0.1:9000"
region = "us-east-1"
bucket = "pop-harness-media"
prefix = ""                        # optional; prefix must end with "/" for a folder namespace
path_style = true
access_key_env = "POPH_MEDIA_S3_ACCESS_KEY"
secret_key_env = "POPH_MEDIA_S3_SECRET_KEY"
```

- Unknown keys are refused by the configuration loader (`deny_unknown_fields`). `max_file_bytes` is the
  single limit enforced on real bytes at every entry (Console pre-check, streamed multipart, inbound declared and
  decoded sizes and outbound `sendMedia`); exactly the limit passes and `limit + 1` fails everywhere. It is
  published to the Console by `GET /admin/v1/ui-config` as `max_file_bytes`. The default is 104,857,600 bytes
  (100 MiB). This limit is only for conversation media: the assistant file library and knowledge uploads keep
  their own 16 MB intake limit (`FileConfig::byte_limit`), and text extraction reads at most 50 MiB per file.
  A file above the extraction input cap still arrives; the assistant is told it was not read.
- Transfers above 20 MiB are serialized one at a time per Evolution server (inbound and outbound share the
  slot); smaller files keep up to 4 parallel slots. Below 10 GiB of free disk, files above 20 MiB wait with
  `storage_low` instead of downloading. Uploads stream to disk, downloads decode straight to a temporary
  file, and outbound media uses multipart with a size-aware timeout (120 s to 10 min). A timed-out media send
  is not retried automatically: the server waits for the WhatsApp confirmation, and after 5 min the operator
  sees "Send not confirmed" with a resend action.
- **Recommended memory with the 100 MiB limit:** `poph` 2,048 MB and the Evolution container 1,536 MB. A
  100 MiB file in base64 JSON costs several hundred MB in the Evolution process; without the extra memory a
  single large file can take WhatsApp down.
- With `backend = "s3"`, `endpoint`, `bucket` and both environment variable names must be present. The key and
  secret are read only from the environment variables named by `access_key_env` and `secret_key_env` (defaults
  `POPH_MEDIA_S3_ACCESS_KEY` and `POPH_MEDIA_S3_SECRET_KEY`). A missing or empty variable refuses startup with
  an error that names the variable and never its value; secrets never appear in logs, errors, `Debug`, metrics
  or API output.
- `endpoint` is validated as an `http(s)` base URL with a host and no path, query, fragment or userinfo. Plain
  `http` to a non-loopback host is allowed with a startup warning (credentials and files travel without
  encryption). `prefix` cannot start with a slash; because keys are `<prefix>orgs/<org>/attachments/<sha256>`,
  the operational convention is to end the prefix with `/` (for example `sim-1/` or `tenant-a/`), otherwise the
  prefix is concatenated directly to `orgs/`.
- **Rolling back the media limit or transcription.** Lowering `max_file_bytes` (or deleting the
  `[transcription]` section) takes effect on the next restart and needs no data change. Note the reverse:
  an older binary refuses configuration sections it does not know, so rolling the binary back requires
  restoring the previous configuration file and database together with it.
- At startup the server runs `HEAD bucket` asynchronously. A failure logs an error and marks the store
  unavailable: the server still starts, inbound messages keep being recorded on the local copy, Console uploads
  answer `503 storage_unavailable` and the store recovers automatically when a later operation succeeds.
  `[media] backend = "disk"` needs no `[media.s3]` section and never contacts a bucket.
- **Storage layout and dedupe.** Every conversation attachment keeps its local copy under the org blob folder
  and, with S3, is also written to `<prefix>orgs/<org_id>/attachments/<sha256>` with the detected MIME as
  `Content-Type`; the bucket must stay private (no anonymous policy), and keys and metadata carry no file name,
  number or user data. The same content in the same org dedupes by hash. The store client uses SigV4 (30-second
  timeouts, no redirects) and reports only status codes; the Harness is the only reader and writer.
- **Reconciliation and sweep.** A task runs on start and every 5 minutes, uploads at most 50 attachments with
  `stored_at IS NULL` whose local copy exists (one at a time) and sets `stored_at`; an hourly sweep per existing
  org deletes unreferenced objects under `orgs/<org>/attachments/` older than one hour. A store error stops the
  pass and retries next time. The per-org object list is assembled in memory, so a very large org uses memory
  proportional to its object count during the sweep; prefixes of deleted organizations are not enumerated and
  are left to manual cleanup. Metrics: `poph_media_store_ops_total{op,outcome}`,
  `poph_media_uploads_total{source,outcome}` and `poph_media_pending_uploads`.
- **Migration and rollback.** Migration `0039_attachment_storage` adds `attachments.stored_at` and a partial
  index; it is additive and the previous binary opens the migrated database. The backup format version is
  unchanged, but the serialized `attachments` rows now carry the nullable `stored_at`: an old backup without it
  imports as `NULL` and is reconciled, while a backup taken after 0039 is refused by a pre-0039 binary as a file
  from a newer version. Rollback is the previous binary with `backend = "disk"`; rows and local copies stay and
  bucket objects are kept; use a pre-upgrade database backup as the restore point for the previous binary. Full
  behavior, authorization, failure texts and privacy rules are in
  [`inbox.md`](../concepts/inbox.md#6-attachments) and the routes in [`api.md`](api.md#attachments).

### Audio transcription (`[transcription]`)

Inbound WhatsApp audio of up to 2 minutes is transcribed by an external speech-to-text provider and the text
is shown under the player and given to the assistant. The section is optional: absent means disabled, and
`poph doctor` warns when it is absent or its key variable is unset.

```toml
[transcription]
url_base = "https://openrouter.ai/api/v1"
key_env = "OPENROUTER_API_KEY"
model = "openai/whisper-large-v3-turbo"
max_seconds = 120
language = ""
zero_data_retention = true
```

- The client posts `POST <url_base>/audio/transcriptions` with the audio as base64 `input_audio`
  (ogg, mp3, m4a, aac, wav, flac and webm are sent directly; other formats play but are not transcribed).
  The key comes only from the environment variable named by `key_env`; it never goes into a file, log or
  report. Calls time out at 60 s and retry up to 3 times on 429, 5xx and network errors; 400, 401 and 402
  do not retry. Each attachment is claimed before the call, so a finished transcription is never redone.
- "Up to 2 minutes" is `round(duration_ms / 1000) <= max_seconds`, using the measured file duration when
  available (the declared WhatsApp duration is the fallback). Longer audio makes **no** provider call: it
  arrives, plays, and both the screen and the assistant say it has no transcription
  (`transcription_status = "too_long"`).
- Privacy: with transcription on, the audio bytes leave the server to the provider — including personal-line
  and no-assistant conversations. With `zero_data_retention = true` only providers OpenRouter lists as ZDR
  are used. Turn the section off (delete it and restart) to stop all transcription calls; existing
  transcriptions stay stored and are deleted with their message by retention.
- The result (`transcription_text`, language, model and `transcription_cost_micros`) is stored on the
  attachment. See [`inbox.md`](../concepts/inbox.md#6-attachments) for the states and the assistant wait.

### Automatic close (`[auto_close]`)

`[auto_close]` configures the automatic closing of conversations whose customer has been inactive.
The routine runs inside the `poph serve` process, as one of its periodic tasks: there is no external
cron and no separate service to schedule. It is disabled by default (`enabled = false`), so nothing is
closed until an operator turns it on, in the file or through the environment.

| Key | Default | Rule |
|---|---|---|
| `enabled` | `false` | turns the automatic close routine on or off |
| `interval_minutes` | `20` | minutes between cycles; 1 to 1440 (`0` is refused) |
| `inactivity_minutes` | `60` | a conversation is eligible only when the customer's last message is older than this many minutes; 1 to 43200 (`0` is refused) |
| `max_per_cycle` | `500` | maximum conversations closed per cycle, across all organizations; 1 to 10000 |
| `channels` | `["whatsapp"]` | conversation channels eligible for automatic close; TOML only (no environment variable) |

`channels` must be non-empty, with lowercase names and no duplicates. The channels `internal`,
`assistant`, `test` and `site` are always excluded from automatic close: putting one of them in
`channels` is a configuration error. Every validation failure names the field (`auto_close.channels`,
`auto_close.interval_minutes` and so on) and refuses startup, so a bad value fails the boot instead of
being silently ignored.

### Update check (`[update_check]`)

`poph serve` reads the public release file
`https://github.com/vallewillian-source/pop-harness/releases/latest/download/update.json` at most once per
24 hours. The request is a plain `GET` of that fixed file: it carries no installed version, installation
name, usage or other identification, and the only thing the destination sees is the normal HTTP access
(and the IP address). The result is cached with its timestamp in `<data>/update-check.json` (JSON written
with the same atomic replacement as `managed.json`), so a restart does not repeat the request before the
next day. A missing network, a timeout, a non-2xx answer or an invalid file is a silent failure: it records
the attempt timestamp and changes nothing else, and it never blocks boot or the server routes.

| Key | Default | Rule |
|---|---|---|
| `enabled` | `true`; off by default when `auth.pop_auth = true` (the external identity that offers the account screens) | turns the daily check on or off; an explicit `true` or `false` wins over the account-login default |

The release file is JSON with `version` (required, `MAJOR.MINOR.PATCH` with an optional leading `v`),
`urgent` (optional boolean), `notes` (optional object of locale to text), `url` (optional public release
page) and `command` (optional update command). The state is exposed only to platform identities at
`GET /admin/v1/instance/update` (`docs/reference/api.md`). `POPH_UPDATE_CHECK` sets `update_check.enabled`.

### Instance capabilities

`GET /admin/v1/orgs/{org_id}/capabilities` is authenticated and org-scoped like its sibling routes. It answers
with the capabilities of the instance without any secret or address: `llm.configured` (true when the instance
resolved its LLM provider key and built the turn engine at startup), `llm.default_model` (the instance
`[llm].model`), `search.ready` (true when the turn engine has the knowledge base), `handoff.native_tool`
(true when the turn engine is built; the engine registers the `transferir` tool unconditionally next to the
closing tool whenever it exists) and `contacts.available` (true when the instance serves the contacts read
and synchronization API).

An agent created without explicit `provider`/`model` (the API default and the `poph agent create` CLI default)
stores empty strings and inherits the instance `[llm]` provider and model. An explicit value wins. See
[`model-providers.md`](../guides/model-providers.md).

~~~toml
[ui]
product_name = "Example Support"
logo_url = "https://cdn.example.com/brand/logo.svg"
login_url = "https://example.com/login"
return_param = "return_to"
token_param = "token"
pop_flow = true

[ui.help]
text = "Talk to the Example support team"
url = "https://example.com/support"

[ui.theme]
accent = "#0a84ff"
"accent-hover" = "#3399ff"

[[ui.links]]
label = "Plan and billing"
url = "https://example.com/billing"

[[ui.modules]]
id = "example-module"
route = "example"
icon = "grid"
assets = "/_example-module/"
api = "/v1/example-module/"
credential = "session"

[ui.modules.label]
"en-US" = "Example"
"pt-BR" = "Exemplo"
~~~

## Environment variables

Non-secret fields (they override the file):

| Variable | Field |
|---|---|
| `POPH_SERVER_ADDRESS` | `server.address` |
| `POPH_SERVER_PORT` | `server.port` |
| `POPH_DATA_DIRECTORY` | `data.directory` |
| `POPH_LOG_LEVEL` | `log.level` |
| `POPH_LOG_FORMAT` | `log.format` |
| `POPH_RETENTION_DAYS` | `retention.days` |
| `POPH_LLM_URL_BASE` | `llm.url_base` |
| `POPH_LLM_MODEL` | `llm.model` |
| `POPH_JEV_ACTIVE` | `jev.active` (`true` or `false`) |
| `POPH_JEV_URL_BASE` | `jev.url_base` |

An empty variable overrides nothing.

| `POPH_FLOWS_ACTIVE` | `flows.active` (`true` or `false`) |
| `POPH_FLOWS_MAX_FLOWS_PER_ORG` | `flows.max_flows_per_org` |
| `POPH_FLOWS_MAX_SOURCE_BYTES` | `flows.max_source_bytes` |
| `POPH_FLOWS_MAX_NODES` | `flows.max_nodes` |
| `POPH_FLOWS_MAX_DATA_BYTES` | `flows.max_data_bytes` |
| `POPH_FLOWS_MAX_TICKS_RULE` | `flows.max_rule_ticks` |
| `POPH_FLOWS_MAX_HEAP_RULE` | `flows.max_rule_heap` |
| `POPH_FLOWS_MAX_DECISION_JUMPS` | `flows.max_decision_jumps` |
| `POPH_FLOWS_CACHE_REVISIONS_MB` | `flows.revision_cache_mb` |
| `POPH_AUTO_CLOSE_ENABLED` | `auto_close.enabled` (`true` or `false`) |
| `POPH_AUTO_CLOSE_INTERVAL_MINUTES` | `auto_close.interval_minutes` |
| `POPH_AUTO_CLOSE_INACTIVITY_MINUTES` | `auto_close.inactivity_minutes` |
| `POPH_AUTO_CLOSE_MAX_PER_CYCLE` | `auto_close.max_per_cycle` |
| `POPH_UPDATE_CHECK` | `update_check.enabled` (`true` or `false`) |
| `POPH_MCP_ENABLED` | `mcp.enabled` (`true` or `false`) |
| `POPH_MCP_PUBLIC_BASE_URL` | `mcp.public_base_url` |
| `POPH_MCP_RATE_LIMIT_PER_MINUTE` | `mcp.rate_limit_per_minute` |
| `POPH_MCP_WRITE_RATE_LIMIT_PER_MINUTE` | `mcp.write_rate_limit_per_minute` |
| `POPH_MCP_MAX_RESULT_CHARS` | `mcp.max_result_chars` |
| `POPH_MCP_MAX_INLINE_BYTES` | `mcp.max_inline_bytes` |
| `POPH_MCP_MAX_UPLOAD_BYTES` | `mcp.max_upload_bytes` |
| `POPH_DATA_MODELS` | `data.models` |
| `POPH_EVOLUTION_URL_BASE` | `evolution.url_base` |
| `POPH_EVOLUTION_WEBHOOK_BASE_URL` | `evolution.webhook_base_url` |
| `POPH_EVOLUTION_INBOUND` | `evolution.inbound` (`webhook` or `websocket`) |
| `POPH_UI_DEFAULT_LOCALE` | `ui.default_locale` (`pt-BR` or `en-US`) |

An empty Evolution variable counts as absent and creates no `[evolution]` section. A section that exists only
because `POPH_EVOLUTION_WEBHOOK_BASE_URL` or `POPH_EVOLUTION_INBOUND` is set still requires `url_base`, from the
file or from `POPH_EVOLUTION_URL_BASE`, exactly like a file section.

`mcp.allowed_origins` has no environment variable: it is a TOML list. `poph doctor` reports whether the MCP
endpoint is enabled.

`POPH_CLUSTER` is not a field of `poph.toml`: it points to the path of the `cluster.toml` for routing between
instances (default: `cluster.toml` in the same directory as `poph.toml`). Format and rules in `docs/concepts/cluster.md`.

`RUST_LOG`, if set, takes priority over `log.level` in the log filter.

## Secrets (environment only)

They never go into a file, report, log or API response. `poph doctor` only shows whether they are set.
Managed mode (`poph serve --managed`) is the exception for `POPH_CIPHER_KEY`: it may be loaded from
`secrets/cipher.key` in the data folder, with the environment variable taking priority (see Managed mode below).

| Variable | Use | Required |
|---|---|---|
| `POPH_CIPHER_KEY` | encryption key for stored secrets (AES-256-GCM, from HR-07) | always |
| variable named by `llm.key_env` (`LLM_API_KEY` in the examples) | model provider | for the agent to answer |
| `TYPESAFE_API_KEY` | Jev | only with `jev.active = true` |
| `EVOLUTION_API_KEY` | Evolution (WhatsApp) | only with the `[evolution]` section |
| `POPH_CLUSTER_SECRET` | shared secret between instances (forwarding HMAC, HR-50b) | only with a `cluster.toml` that declares instances |
| `POPH_MEDIA_SIGNING_KEY` | HMAC-SHA256 key of the optional `exp`/`sig` conversation attachment URLs (600 s TTL); the Console uses bearer downloads and does not need it | only when a client sends signed attachment URLs |
| `POPH_MEDIA_S3_ACCESS_KEY` / `POPH_MEDIA_S3_SECRET_KEY` | S3/MinIO credentials for the `[media.s3]` store; the names are configurable through `media.s3.access_key_env` and `media.s3.secret_key_env` | only with `[media] backend = "s3"`; a missing variable refuses startup by name |
| `POPH_MATRIX_AS_TOKEN` | Application Service token of the Matrix module, which Harness presents to Synapse | only with `[matrix] enabled = true` |
| `POPH_MATRIX_HS_TOKEN` | Application Service token that Synapse presents to Harness | only with `[matrix] enabled = true` |
| `POPH_MATRIX_ADMIN_TOKEN` | Synapse administrative API (deletes expired media) | **phase 2**; not read yet |

`TYPESAFE_API_KEY` and `EVOLUTION_API_KEY` keep the same names in existing installations, so the same
environment can be reused. Existing installations whose environment provides `ANTIGRAVITY_API_KEY` keep it by
setting `key_env = "ANTIGRAVITY_API_KEY"` in `[llm]`. An empty value or one with only spaces counts as missing.

The Matrix module has its own rule: **off, nothing from it is loaded**. Without `[matrix]` in the file, or with
`enabled = false`, the section's configuration is not checked (it may be empty), the two tokens are not read,
and no task or route of the module exists. With `enabled = true`, the section is validated — the error names the
key and never repeats the value — and both tokens become required: if one is missing, startup refuses with the
variable name, without printing the value. The tokens live in the `Sensitive` type and do not appear in `Debug`,
`Display`, logs, errors or responses (`crates/poph-matrix/src/config.rs`).

The Matrix API client (`crates/poph-matrix/src/client.rs`, MX-09) uses a **fixed 10 s limit per call**
(`TIME_LIMIT_DEFAULT`): the `[matrix]` section has no timeout key, and `concurrency` and `interval_ms` belong to
the loop, not to the client. A `429` with `retry_after_ms` is expected and retried **once** (up to 60 s of wait);
beyond that the client returns the error with the requested wait, and the loop is the one that waits. No other
retry happens inside the client: the loop decides based on transient errors (network, timeout, 429, 5xx) and
definitive ones (4xx, response outside the contract).

### Application Service registration (`poph matrix registration`)

```bash
poph matrix registration --output /etc/poph/registro.yaml --url https://harness.exemplo.com
poph matrix registration --verify /etc/poph/registro.yaml
```

- Registration works without an org context. It reads the `[matrix]` section and the two tokens from the
  environment and writes the file with **0600** permissions on Unix, including when `--force` replaces an
  existing file. Keep the generated registration out of version control. The CLI never prints either token.
- `--url` is the address where **Synapse reaches Harness** (the section's `homeserver_url` is Synapse's address).
  Without `--url`, `POPH_MATRIX_URL_AS` is used.
- `--id` (default `poph-matrix`) becomes the Application Service `id`; in phase 3, each instance has its own.
- Registration validates the Matrix settings as enabled, including when the module is off. The registration
  defines the Application Service for the instance independently of the module's current state.
- The generated YAML sets `rate_limited: false` to keep Synapse from throttling bursts by the bot. The instance's
  exclusive user and alias namespaces coexist with the non-exclusive `#dep_.*` alias shared with the Python
  registration.
- `--verify` reads the generated YAML and the repository's registration template. It accepts top-level
  scalars and the `users`, `aliases` and `rooms` namespace groups. It ignores the room list and reports
  unsupported syntax by line where it can. It compares `url`, `sender_localpart`, `rate_limited`,
  `namespaces.*` and both tokens. Token diagnostics identify the affected field without printing its value.
- Synapse reads registrations at startup. Restart the environment's Synapse after generating one.

### Operating the Matrix module per org (`poph matrix state|enable|disable|space`)

```bash
poph --offline --org loja matrix state [--json]
poph --offline --org loja matrix enable [--json]
poph --offline --org loja matrix disable [--json]
poph --offline --org loja matrix space [--json]
poph --offline --org loja matrix space --department <id> [--space <!id|#alias>] [--json]
poph --offline --org loja matrix space disable --department <id> [--json]
```

- Like the other administrative CLI commands (`org`, `department`, `token`), they require `--offline` and `--org`
  (slug or id) and work directly on the database. The CLI does **not** use a token and does **not** talk to the
  server. `poph serve` picks up the change in the next cycle, without restarting.
- `state` shows whether the module is on, the backfill cutoff, how many messages are still to be mirrored, the
  isolated failures and the last reason. It does not show whether Synapse is responding: that probe runs on the
  server (in the API, the `connected` field).
- `enable` and `disable` read the org's version (the same one as the API's `ETag`) before writing. If it changes
  between the read and the write, nothing is written and the exit code is `3`. Turning off keeps the backfill
  cutoff and does not delete any room or space.
- `space --department` creates the department's space; with `--space` it links a space that already exists in
  Element (id `!…` or alias `#…`). It talks to the Synapse in `[matrix]`, so it requires `POPH_MATRIX_AS_TOKEN` and
  `POPH_MATRIX_HS_TOKEN` in the environment. Repeating it does not create a second space.
- `space disable --department <id>` removes the department's space only from Harness. Nothing leaves Element.
  On the next conversation change for that department, the room is placed back into the same space.
- `space` without `--department` lists the org's spaces.
- Output: `0` ok; `1` error (org or department does not exist, configuration, Synapse or database); `3` the version
  changed between the read and the write. `--json` has a stable format, with `report_version` = 1.
- Unlike the API, the command writes audit records with the actor `cli`.

## Managed mode (`poph serve --managed`)

`poph serve --managed` is the startup path used by the container image and the system service. Without
`--managed` nothing changes: no managed file, folder or lock is created besides the databases and logs the
standard startup already writes.

At startup, before opening the databases:

1. **Exclusive lock.** `<data>/managed.lock` is created with `0600` and locked exclusively for the life of
   the server. A second `poph serve --managed` on the same data folder fails with a clear error naming the
   lock; it does not migrate or write anything. `poph token global --save` uses its own short-lived
   `managed-write.lock` so it can append a token while the server runs.
2. **Newer database refused.** If `harness.db` or `rag.db` is above the schema version supported by the
   binary, startup fails with a clear error before creating keys, tokens or backups.
3. **Cipher key.** Precedence: non-empty `POPH_CIPHER_KEY` in the environment, then
   `<data>/secrets/cipher.key`. If neither exists and there is no database yet, a random 64-hex key is
   written to `secrets/cipher.key` (`0600`, folder `secrets/` `0700`, atomic write). If a database already
   exists and the key is missing, startup fails and does not create another key: restore the file or set
   `POPH_CIPHER_KEY`. When the variable is set, no key file is created or changed.
4. **First admin token.** When `managed.json` has no managed token, a global token (`pophg_...`) is generated,
   its Argon2id hash is stored in `<data>/managed.json` (`0600`, `version = 1`, `tokens[]`), and the plain
   value is written to `<data>/first-admin-token` (`0600`, atomic write). The log shows only the path and the
   `cat` command to read the file, never the token, hash or key. Further starts reuse the stored tokens and do
   not create another token; while `first-admin-token` exists the log and `poph doctor` warn to read it and
   remove the file after storing the token. Managed hashes are added to `[admin].global_tokens` in memory
   alongside any configured in the file.
5. **Backups before migration.** If an existing `harness.db` or `rag.db` is behind the target schema
   version, each existing database is copied coherently with SQLite `VACUUM INTO` into
   `<data>/backups/<version>-<UTC-timestamp>/` (`version` is the harness schema before migration, or the RAG
   schema when only RAG is behind; the stamp is `YYYYMMDDTHHMMSSmmmZ`; folder `0700`, copies `0600`). Each
   copy is checked against the source schema version. Only after both copies succeed does `poph migrate` run;
   any copy failure aborts startup without migrating. Only the three newest backup folders are kept;
   pruning runs only after a successful migration and never removes the backup just created, so failed
   migration retries keep the original pre-upgrade snapshot. No backup is taken when the databases are
   already current or on a fresh data folder.
6. **Recovery token.** `poph token global --save` (`--config` or `POPH_DATA_DIRECTORY` selects the data
   folder) appends a new global token label and hash to `managed.json` and prints the value once; it does not
   write a TOML block or recreate `first-admin-token`. Restart the server to accept the new token.
7. **Saved model settings and in-process reload.** In managed mode `managed.json` may also carry `model` with
   `url_base`, `model` and `encrypted_key`. The key is stored only as the hex encoding of the AES-256-GCM blob
   produced by the managed cipher key; the plaintext key is never written to a file, returned by an API or
   logged. Precedence for the default `[llm]` endpoint is resolved per field as default < saved < file <
   environment: a `url_base` or `model` set in `poph.toml` or by `POPH_LLM_URL_BASE`/`POPH_LLM_MODEL` wins over
   the saved value and is read-only; the missing saved field fills the other side of the pair before the
   combined endpoint is validated. A key set in the environment variable named by `llm.key_env` wins over the
   saved key and is read-only; without that variable the decrypted saved key is used.
   Saving a new model does not write it immediately. The candidate is validated (configuration rules, URL
   parsing and API-key header compatibility), assembled, bound and passed through the fallible startup recovery
   before it is written to `managed.json`; the write happens on confirmation under the managed write lock and
   preserves token entries appended concurrently. Only then is the server reloaded in the same process: it
   stops accepting new connections, signals open event subscriptions (organization events and site events) to
   end, and lets finite HTTP responses finish; the turn dispatcher stops and in-flight Flow turns, site turns,
   adapter turns and the current outbound send are awaited. Its drain deadline is the larger of 180 s and
   `llm.timeout_seconds` + 30 s; if it expires the remaining workers are aborted and joined before restarting.
   Pending inbox items, outbox items and site/adapter turn rows stay in the databases, and the new server reuses
   the same store, managed lock and migrated databases without running migrations or creating a second lock.
   If validation, assembly, binding, startup recovery or the confirmation write fails, the candidate is never
   written, the previous settings stay on disk and in memory, the previous server starts again, and the
   sanitized reason is recorded in the reload status and the log. Without `--managed` nothing is saved or
   reloaded.

The path resolution for `data.directory` follows the Configuration precedence. `poph doctor` reports the
environment variable as set when `secrets/cipher.key` supplies the cipher key, and warns while
`first-admin-token` exists without reading its contents.

## `poph doctor`

```
poph doctor            # readable output
poph doctor --json     # stable output for machines (report_version = 1)
poph --config config.toml doctor
```

Checks: the binary and the compiler used; the configuration file; valid configuration; the flows module (`flows.active` and the caps in use, as information); the data folder (exists and
accepts writes, or can be created); `harness.db` and `rag.db` (SQLite format and schema version, read from the
`schema_migrations` table, in read-only mode); required variables.

- The build script records the version reported by Cargo's `RUSTC`, without adding a build dependency.
  `poph doctor` reads that embedded value to report the compiler used for the binary.
- It writes only a test file in the data folder and deletes it right after.
- A missing database is a **warning** (create it with `poph migrate`). A database that exists but is not SQLite is an **error**.
- While `first-admin-token` exists in the data folder, `poph doctor` reports a **warning** to read it with `cat` and remove it; `POPH_CIPHER_KEY` counts as set when `secrets/cipher.key` supplies the key.
- With the flow engine off, the report shows a **warning**, not an error: cases keep being created, only the engine stays stopped. The caps always appear, because they apply even with the engine off (validation runs first).
- Exit code: `0` no error (warnings do not count); `1` with an error; `2` when it runs without a command.

## `poph migrate`

```
poph migrate            # text: version before → after and what was applied
poph migrate --json     # report_version = 1: harness, rag, ja_estava_em_dia
```

Creates and/or updates `harness.db` and `rag.db` from the configuration. It is **idempotent**: running it again
applies nothing and exits with `0`. Run it with the server stopped — the server opens its own write connection, and
the storage rule is one writer at a time. The server also migrates on its own when it opens the database. The schema,
the tables and the storage decisions are in `docs/reference/data.md`.

## `poph model install`

```
poph model install           # text
poph model install --json    # report_version = 1: files, bytes, sha256 and situation
```

Downloads to `data.models` the embedding model (int8, 118 MB) and the tokenizer (9 MB). Each file is downloaded to a
temporary name, its sha256 is checked, and only then does it get the final name: a wrong hash never stays in the
folder. A file that already checks out is not downloaded again.

- It is the **only** command that downloads a model. A turn never downloads silently: if the model is missing, the
  error tells you to run `poph model install`.
- Model loading: checks the sha256 values at startup; if a file is missing or different, Harness does not start and
  the error says what to do.
- Exit code: `0` installed; `1` with an error (in `--json`, the error is in the `error` field).

## Logs

- Output goes to standard error (stderr), so the `doctor` JSON stays valid on stdout.
- `poph serve` installs the subscriber at startup: without it the WhatsApp route and the shutdown loop leave no
  trace. The level comes from `RUST_LOG` when it is set, otherwise from `log.level`.
- Turn context: `turn_context(org, agent, conversation, turn)` in the `poph` crate. Nothing in the binary uses it yet:
  the turn that opens it arrives in HR-13. The tests of the module already use it.
- The embedding model runtime writes hundreds of `INFO` lines on every load (HR-26h). By default it stays at `warn`;
  to see it, set the `ort` target in `RUST_LOG`.
- Rule: no customer content and no secrets. Sensitive values use `Sensitive`, which prints as `[hidden]`.

## CLI conventions

- The administrative commands that work directly on the database (`org`, `token`, `category`, `department`, `kb`
  and `file`) require `--offline`: the server-backed mode does not exist yet.
- A business error exits with `1` and a message in English on stderr; the value of a token only appears when it
  is created. Wrong command-line usage exits with `2` and is decided by the parser.
- Token generation uses `rand_core` with `getrandom` enabled to obtain randomness from the operating
  system through `OsRng`.
- `--json` is a stable format with `version_report: 1` and never carries a secret.
- `department delete` never deletes conversations or agents: the fields that pointed to the department (the agent's
  default department and transfer department) become empty.

## Sections documented elsewhere

The file has sections whose rules live with their subject, not here:

| Section | Rules in |
|---|---|
| `[turn]` (`dispatch_interval_ms`, `model_failure_attempts`, `model_failure_delay_ms`, `inbound_quiet_ms`; `inbound_quiet_ms` defaults to 0 and accepts 0 to 10000: the dispatch loop waits that long after the last inbound message of a conversation before dispatching its queued entries, so a burst of quick messages is answered in one turn) | [`turn.md`](../concepts/turn.md) |
| `[handoff]` (automatic message and the risk guidance) | [`jev.md`](../concepts/jev.md) |
| `[admin].global_tokens` (label plus Argon2id hash; the clear value only exists in `poph token global` output) | [`api.md`](api.md) |
| `[cluster]` (`cluster.toml`: instances, org map, fingerprint) | [`cluster.md`](../concepts/cluster.md) |

## Metrics registry

`poph-types` keeps the in-memory registry only (`Registry`, `Counter`, `Gauge`, `Histogram`, `BaseMetrics`);
`/metrics` renders it in the Prometheus text format. Two rules apply to every name: it must start with
`poph_` and use lowercase letters, digits and `_` only, and each name is registered **once** — registering
the same name again is an error. The catalog and what each metric means are in [`api.md`](api.md).

The automatic close loop registers `poph_auto_close_conversations_total` (conversations it closed),
`poph_auto_close_cycles_total` (cycles executed), `poph_auto_close_cycle_failures_total` (cycles that ended
with at least one failure) and `poph_auto_close_last_cycle_duration_seconds` (duration of the last cycle,
in whole seconds, so a sub-second cycle reads 0; the cycle log carries `duration_ms`).

## Tests

```
cd apps/pop-harness && bash scripts/ci.sh
```

The `poph` tests prove precedence, errors with their origin and key, valid JSON, and that the secret sentinels do not
appear in stdout, stderr or in a `trace` log in JSON.
