# Integration plugin protocol

> Contract: PRD §8.3. Code: `crates/poph-types/src/integration.rs` (types) and
> `crates/poph-plugins/` (supervisor). Fixture plugin: `crates/poph-plugins/tests/fixtures/plugin_fixture.rs`.
> Tests: `crates/poph-plugins/tests/protocol.rs`.

This is the contract that a POP Harness channel implements. It applies to the two formats in V1:

- **native** — a Rust module that implements the `Integration` trait directly in the process (the WhatsApp
  channel from HR-26 is the case);
- **external process** — a separate program that speaks the protocol in this document with the Harness.

The Console (HR-38) draws the configuration form for any integration from the **JSON Schema of the manifest**,
with no code per channel.

## 1. Why JSON-lines over stdio (and not a Unix socket)

The plugin is a child of the Harness: the supervisor opens it and receives its `stdin`/`stdout`.

- **Lifecycle tied to the process**: the end of the plugin becomes `EOF` immediately, with no connection timeout and
  no orphan socket to clean up after a crash;
- **Real isolation per process**: a plugin that hangs, crashes or prints garbage shares no memory, descriptor or event
  loop with the server or the other integrations;
- **One line = one message**: you can read the traffic with `cat` and test the plugin with `echo`;
- **No port or system permission**: nothing to open in a firewall, nothing to authenticate on a socket entrance (the
  owner of the process is the Harness, which already handed over the secrets in the handshake).

The Unix socket is left for the day two Harness instances need to share the same plugin — which V1 does not do
(routing is static per org, D4). The contract does not change: the messages are the same.

## 2. Protocol version

`PROTOCOL_VERSION` (today **1**) goes in the handshake on both sides. The supervisor refuses a different version with
`incompatible protocol: the host speaks 1 and the plugin spoke N` ("incompatible protocol: the host speaks 1 and the plugin
spoke N"). There is no negotiation and no "try best effort".

A **new optional field** does not change the version: the reader ignores what it does not know (`serde` without
`deny_unknown_fields`). Did a field change from optional to required, change type, or a message get removed? Bump the
version.

## 3. Handshake

First line the host writes to the plugin's input:

```json
{"kind":"handshake","protocol":1,
 "integration":"01a1f6a5-cd9b-7000-8000-000000000000",
 "org":"01a1f6a5-cd9b-7000-8000-000000000001",
 "kind":"whatsapp",
 "config":{"instance":"pop-atende"},
 "secrets":{"apikey":"…"}}
```

- `integration` and `org` are UUID v7 (the same ids as in the database).
- `config` is what the operator filled in the form (validated against the manifest schema by the API/Console, not by
  the supervisor).
- `secrets` (secrets) is the **only** place through which a secret reaches the plugin. It never goes in the
  environment or on the command line: `argv` shows up in `ps`/`/proc`, and third-party logs copy the environment.
- The plugin **does not inherit** the Harness environment. The process receives only `PATH`, `HOME`, `LANG`, `LC_ALL`,
  `TZ`, `TMPDIR` and whatever is declared in `PluginOptions::with_env` — the LLM, Jev and encryption keys stay out
  of reach of a third-party program.

The first line the plugin sends back is the acceptance, with the manifest:

```json
{"kind":"handshake_ok","protocol":1,
 "manifest":{
   "name":"WhatsApp","kind":"whatsapp","version":"1.0.0","protocol":1,
   "capabilities":{"text":true,"image_in":true,"file_in":true,"file_out":true,
                  "typing":true,"read_receipt":false,"reply":false},
   "limits":{"max_attachment_bytes":16777216,"max_text_bytes":65536,
              "accepted_kinds":["image/png","application/pdf"]},
   "configuration":{"type":"object","properties":{"instance":{"type":"string"}}},
   "secrets":{"type":"object","properties":{"apikey":{"type":"string"}}}
 }}
```

The manifest needs `name`, `kind`, `version`, `protocol` and `configuration`; `capabilities` and `limits` have defaults.
`configuration` and `secrets` are **JSON Schema of an object** (`type: "object"`) — this is the minimum the supervisor
checks; the rest of the schema belongs to the Console.

Nothing else is accepted before `handshake_ok`: a message outside this is counted as garbage.

## 4. Messages

One JSON message per line, in both directions. `\n` ends a line; `\r\n` is also accepted; an empty line is ignored.

### Host → plugin

| `kind`      | Fields                          | Plugin reply                             |
|-------------|---------------------------------|------------------------------------------|
| `handshake` | `protocol`, `integration`, `org`, `kind`, `config`, `secrets` | `handshake_ok` |
| `command`   | `id`, `command`                 | `result` with the same `id`           |
| `health`     | `id`                            | `health` with the same `id`               |
| `shutdown`  | —                               | none: the process must exit              |

`command` is one of three (`kind` inside `command`):

```json
{"kind":"comando","id":7,"comando":{"kind":"send_text","idempotencia":"turn:0",
   "peer":"5511999999999","text":"hello"}}

{"kind":"comando","id":8,"comando":{"kind":"send_file","idempotencia":"turn:1",
   "peer":"5511999999999","name":"manual.pdf","mime":"application/pdf",
   "size_bytes":1234,"sha256":"…","blob_ref":"<org>/<sha256>","caption":"segue o manual"}}

{"kind":"comando","id":9,"comando":{"kind":"set_presence","peer":"5511999999999",
   "state":"digitando"}}      // digitando | pausado  (typing | paused)
```

`idempotency` comes from the `(turn_id, seq)` of the `outbox` (D11): if the plugin can deduplicate on the channel
side, use this key. The same file may be resent after a crash — delivery is "at least once".

### Plugin → host

| `kind`         | Fields                                  | When |
|----------------|-----------------------------------------|------|
| `handshake_ok` | `protocol`, `manifest`                | reply to the handshake |
| `event`       | `event` (`InboundEvent`)               | a customer message arrived |
| `state`       | `state` (`connected`/`disconnected`/`qr`/`error`) | the channel state changed |
| `result`    | `id`, `ok`, `error` (when `ok=false`)    | reply to a `command` |
| `health`        | `id`, `health` (`ok`, `detail`)         | reply to `health` |
| `error`         | `code`, `message`, `transient`     | unsolicited problem (becomes an `error` state event) |

Normalized incoming event:

```json
{"kind":"event","event":{
  "integration":"01a1f6a5-…","external_id":"wamid.ABC","peer":"5511999999999",
  "sender":null,"text":"I want a quote","attachments":[],"occurred_at":1795140000000,
  "reply":{"external_id":"wamid.XYZ","author_name":"Ana","kind":"image",
           "text":"this one?","file_name":"photo.jpg","mime":"image/jpeg",
           "thumbnail":{"mime":"image/jpeg","data":"<base64>"}}}}
```

`external_id` is the idempotency key of the delivery (the `inbox` uses `(integration_id, external_message_id)`); `peer`
is the contact/room; `occurred_at` is in milliseconds.

Attachment, in the two forms from the PRD:

```json
{"source":"blob","name":"manual.pdf","mime":"application/pdf",
 "sha256":"<64 hex>","size_bytes":1234}
{"source":"bytes","name":"foto.jpg","mime":"image/jpeg","dados_base64":"…"}
```

(`source` means source: `blob` or `bytes`.)

The supervisor refuses an event without `external_id`/`peer`/`occurred_at`, with a sha256 that does not have 64 hex
characters, or with an empty attachment — and counts it in `invalid_events` without delivering it to the engine.

### Replies (quoting a message)

A channel that can quote declares `"reply": true` in `capabilities` (absent or `false` by default; the Rust types
omit it from the JSON when it is `false`). `PROTOCOL_VERSION` stays **1**: `reply` is a new optional field, and a
payload written before it existed parses with no reply.

`InboundEvent.reply` is an `InboundReply`, present only when the message quotes another one:

| Field | Meaning |
|---|---|
| `external_id` | id of the quoted message in the channel (required) |
| `peer` | conversation of the quoted message, only when it is not this conversation |
| `from_account` | `true` when the account itself sent the quoted message (own device or line) |
| `author_address`, `author_name` | address and display name of the quoted message's author, when known |
| `kind` | `text`, `image`, `video`, `gif`, `sticker`, `voice`, `audio`, `document`, `location`, `contact`, `poll` or `other`; an unknown value reads as `other` |
| `text` | quoted text or caption, at most 600 characters |
| `duration_ms`, `file_name`, `mime` | duration, file name and content type of the quoted message, when they apply |
| `thumbnail` | `{mime, data}` with the thumbnail in base64 (at most 16 KiB before encoding), when the channel has one |

Every field but `external_id` is optional and is omitted from the JSON when empty. A reply whose text passes 600
characters or whose thumbnail passes 16 KiB decoded fails `InboundEvent::validate`, like an invalid attachment.

`SendText.reply` and `SendFile.reply` carry the same content fields as an `OutboundReply`, plus `external_id`
(required), `chat_address` (the quoted message's conversation address, instead of `peer`) and `author_address`.
A quoted command is addressed only to a channel that declares `capabilities.reply`; a channel that does not keeps
receiving the plain command, with no `reply` field.

**Implementing replies in a plugin.** The host side needs no new message kind; the queue link
(`poph-agent/src/queue_integration.rs`) forwards `event.reply` on the way in (`InboxChannel`) and
attaches the resolved `OutboundReply` on the way out (`SendByChannel`), only when the manifest
declared the capability. A plugin that implements replies:

1. declares `"reply": true` in `capabilities` in the `handshake_ok` manifest;
2. on every inbound message that quotes another one, fills `event.reply` as in the table above —
   `external_id` required, `peer` **only** when the quoted message lives in another conversation,
   `from_account` when the account itself sent the quoted message, and the summary capped at 600
   characters of text and 16 KiB decoded of thumbnail (a thumbnail without a mime type, non-base64
   data, or either limit passed fails validation and the event counts as invalid);
3. on `send_text`/`send_file`, reads `command.reply` when present and renders the quote from it:

```json
{"kind":"command","id":11,"command":{"kind":"send_text","idempotency":"turn:3",
  "peer":"5511999999999","text":"Yes, that one",
  "reply":{"external_id":"wamid.XYZ","chat_address":"5511999999999",
           "author_address":"5511888888888","author_name":"Ana","kind":"image",
           "text":"this one?","file_name":"photo.jpg","mime":"image/jpeg",
           "thumbnail":{"mime":"image/jpeg","data":"<base64>"}}}}
```

When `reply` is present, `external_id` and `chat_address` are always set by the host (the address of
the quoted message's conversation, resolved at send time; a retry resolves it again). The summary
fields beyond that are whatever was stored: `text` may be absent, and kind `other` is omitted on the
wire, so a plugin must render a quote that may hold little more than the id. When no external
reference for the quoted message exists, the host sends the plain command with no `reply` at all and
records the delivery as skipped — a plugin never receives a half-built quote. Answer the command with
the usual `result`; how the quote looks on the customer side is the plugin's own rendering.

## 5. Limits, deadlines and restart policy

| Item | Default | What happens when it is exceeded |
|---|---|---|
| Message size (both directions) | 1 MiB | the plugin's line is discarded — and everything up to the next `\n` with it — and counted as junk; a host message is refused with `message of N bytes passes do limit of M` ("message of N bytes exceeds the limit of M") (the plugin is **not** brought down) |
| Handshake | 5 s | process killed, failure counted, restart scheduled |
| Command | 10 s | process killed, failure counted, restart scheduled; the caller gets "tempo esgotado" (timed out) |
| Health | 3 s | same |
| Consecutive failures | 5 | the integration becomes `Caida` (down): it no longer restarts on its own |
| Wait between restarts | 500 ms × 2, up to 60 s | — |
| Shutdown | 500 ms | after that the process is killed (`SIGKILL`) |

A command that exceeds its deadline brings the process down: the other commands in flight on the same integration fail
as "unavailable" (unavailable, transient) and are retried by the `outbox`. This is the price of not letting a stuck
process hold the queue.

The failure count **does not** reset when the plugin starts: starting does not prove it is healthy (a plugin that
crashes on every command starts every time). It resets when the plugin **answers** a command or a health check. So a
plugin that hangs on every delivery stops being restarted after the cap, instead of dropping messages forever.

The read queue is limited (256 lines): a plugin that prints in a loop fills the operating system's pipe and gets
blocked on writing, instead of filling the Harness's memory.

`Caida` is a final state for the supervisor: anyone who wants to try again creates a new `Supervisor` (the
Console/CLI can expose a "reconnect"), or restarts the Harness process.

## 6. Counters (for `/metrics` and for the "why" in the Console)

`CounterReport` (from `Supervisor::counters`): `lines`, `junk` (a line outside the protocol or above the cap),
`events`, `invalid_events`, `states`, `commands`, `health_checks`, `handshakes`, `failures` (consecutive),
`restarts`, `timed_out`, `aborts`. They are per integration — never summed across orgs.

## 7. Minimal plugin example

A program that only does the handshake and returns the required replies (Rust, with no dependency beyond `serde_json`):

```rust
use std::io::{BufRead, Write};
use serde_json::json;

fn main() {
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    // 1. handshake
    let _handshake = lines.next().expect("handshake").expect("linha");
    println!("{}", json!({
        "kind":"handshake_ok","protocol":1,
        "manifest":{"name":"Eco","kind":"eco","version":"1.0.0","protocol":1,
                     "capabilities":{"text":true},
                     "configuration":{"type":"object","properties":{}}}
    }));
    std::io::stdout().flush().ok();
    // 2. request loop
    for linha in lines {
        let Ok(pedido) = serde_json::from_str::<serde_json::Value>(&linha.unwrap()) else { continue };
        match pedido["kind"].as_str() {
            Some("comando") => println!("{}", json!({"kind":"result","id":pedido["id"],"ok":true})),
            Some("saude") => println!("{}", json!({"kind":"saude","id":pedido["id"],"saude":{"ok":true}})),
            Some("encerrar") => break,
            _ => {}
        }
        std::io::stdout().flush().ok();
    }
}
```

The real plugin used to test the contract is `tests/fixtures/plugin_fixture.rs` (modes `normal`,
`hang_on_handshake` (hangs at handshake), `hang_on_command` (hangs on command), `hang_on_first_command` (hangs on
first command), `crashes_after_handshake` (crashes after handshake), `crashes_on_first_command` (crashes on first
command), `crashes_on_every_command` (crashes on every command), `junk` (garbage), `wrong_protocol` (wrong protocol),
`invalid_manifest` (invalid manifest)). The mode names are identifiers used by the tests.
It exists only for the tests: the distribution package (`scripts/build-dist.sh`) does not include it.

The fixture also honours `config.dump_dir`: it writes there `args.txt`, `env.txt`, `secrets.txt` (secret
names and lengths only — the value is never written to disk) and `commands.jsonl`, plus the marker files
`stuck-once` and `crashed-once` for the "first command only" modes, and `exit.txt` on `shutdown`.
That dump is how the tests prove what actually **arrived** in the plugin: that the secret travels only in
the handshake and never through argv or the inherited environment. The `junk` mode prints one non-JSON
line and one 2 MiB line (above the 1 MiB cap); both must be discarded and counted as junk. With the cap of
three consecutive failures, `crashes_on_every_command` makes the supervisor mark the integration down and stop
restarting it.

## 8. How the Harness uses the contract

```rust
use poph_plugins::{PluginOptions, Supervisor};
use poph_types::Integration;              // the trait, the same for native and plugin

let options = PluginOptions::new("/opt/poph/plugins/whatsapp", integracao_id, org_id)
    .with_kind("whatsapp")
    .with_config(config_do_operador)
    .with_secret("apikey", segredo);      // only goes in the handshake

let channel = Supervisor::start(options, receptor).await?;     // handshake already done here
channel.send_text(comando).await?;                             // through `Integration`
let saude = channel.health().await?;
channel.shutdown().await;
```

For tests and for a consumer that has no destination of its own, `poph_plugins::EventCollector` implements the same
trait keeping every event in memory (`all`, `inbound`, `states`, `count`, `wait_for`).

The receiver implements `poph_types::Receiver`: it receives `EventIntegration::Entry(InboundEvent)` and
`EventIntegration::State(EventState)`. The ready-made link between the contract and the queues is in
`poph-agent/src/queue_integration.rs` (HR-27): `SendByChannel` (outbox item → `OutboundCommand`) and `InboxChannel`
(`InboundEvent` → `inbox`). The full example is `docs/guides/channel-plugin-example.md`.

<a id="81-the-manifest-on-the-server-hr-44c"></a>

## 8.1 The manifest on the server

The server does not store the manifest: it asks the plugin. `[plugins].integrations` declares `kind` + `program`
(+ `arguments`); on the first read of the manifest (route `GET /admin/v1/orgs/{org_id}/manifests/{kind}` or the first
configuration of an integration of that type), the server starts the process through the supervisor, does the
handshake, reads the `manifest`, ends the process and keeps the result in memory. A failure is cached for 30 s so it
does not turn into a loop of processes.

What validates the operator's configuration against the schemas is the API (`docs/reference/api.md`), with the subset of JSON
Schema described there: `type`, `required`, `enum`, `minLength`/`maxLength`, `minimum`/`maximum` and nested
`properties`.

The catalogue serializes manifest resolution under a mutex so concurrent requests cannot start the same plugin
twice. A successful handshake is cached for the lifetime of the server. The list uses the same cache as an
individual lookup and returns items in kind order. One failed plugin appears as unavailable without failing
the list. Responses contain the declared kind, availability, and public manifest metadata or an operator-facing
message. The server does not send integration configuration or secrets to this handshake. Program paths and
system errors stay in the server log.

## 9. What does not exist yet

- **External plugin as a channel in `poph serve`**: the server starts the plugin only to read the manifest
  (`[plugins].integrations`, `poph-server/src/manifests.rs`). Receiving and sending customer messages through an
  external plugin inside the server is not connected; the link between the contract and the queues exists
  (`poph-agent/src/queue_integration.rs`, `docs/guides/channel-plugin-example.md`) and is exercised by a test.
- **Re-encryption of secrets** (`integrations.secrets_enc`) when `POPH_CIPHER_KEY` changes.
- **Observer channel for the conversation** (Matrix): see `docs/reference/channel-contract.md` §7.
- **Contact observation batches over stdio**: the `contacts` and `start_conversation` manifest capabilities exist
  (see `channel-contract.md` §2), and the server-side batch contract (`ContactObservation`, sync, events, backup) is
  in [`contacts.md`](../concepts/contacts.md), but no wire message carries a batch yet; today only the native channels
  produce observations, inside the server.

The native WhatsApp channel (HR-26) and the Console form generated from the manifest (HR-44) exist.
