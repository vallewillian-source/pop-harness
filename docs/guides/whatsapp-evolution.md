# EvolutionAPI client (`poph-evolution`)

First piece of native WhatsApp (HR-26a). It talks to EvolutionAPI through the same routes and bodies
that POP Atende uses (`core/integrations/evolution_api.py`, `core/integrations/evolution.py`).

For installation, connecting a number and running beside n8n, see
[WhatsApp and n8n](../getting-started/whatsapp.md). This page is the technical reference for the client and
its operations.

## Deployment, version and coexistence

The two deployment paths, the steps in the Console and the full coexistence table are in
[WhatsApp and n8n](../getting-started/whatsapp.md). The facts the client depends on:

- **Version.** The Compose package pins `evoapicloud/evolution-api:v2.3.8` by digest, with PostgreSQL
  17.12. The `latest` line is 2.4.0: without an activated license its routes answer `503 LICENSE_REQUIRED`,
  and POP Harness has not been tested with 2.4.0.
- **License and telemetry.** Evolution API is an independent project under the Apache License 2.0 with
  additional conditions; its license asks for a clear notice that Evolution API is used, visible to
  administrators and from the documentation or settings page. The package sets `TELEMETRY_ENABLED=false`.
  Evolution's default (`TELEMETRY_ENABLED` unset or `true`) sends the route called, the version and the time
  to `log.evolution-api.com/telemetry` (or `TELEMETRY_URL`); a self-hosted Evolution may have it on.
- **Own instance and n8n.** Pairing creates or reuses the channel's own instance (`poph-<id>` by default) and
  registers a webhook only on it; the Console has no field for an existing instance. Do not set
  `evolution_instance_name` to an instance owned by n8n: the channel can take over its webhook, and pairing
  by code or deleting the channel deletes or recreates that instance. Keep the global webhook off
  (`WEBHOOK_GLOBAL_ENABLED=false`) and never link the same number in both systems.
- **Delivery window.** In `webhook` mode Evolution retries a failed delivery 10 times with growing waits,
  about 20 minutes by default; if POP Harness stays down longer, the message can be lost. `websocket` mode
  recovers up to 6 hours from Evolution's store (`catchup_max_lookback_secs = 21600`) but its global socket
  sees events from every instance.

## Operations covered

| Operation | Route | Retries? |
|---|---|---|
| Create instance | `POST /instance/create` | no |
| Pair (QR and code) | `GET /instance/connect/{instance}` (with `?number=` for a code) | yes, once |
| Connection state | `GET /instance/connectionState/{instance}` | yes, once |
| List instances | `GET /instance/fetchInstances` | yes, once |
| Disconnect | `DELETE /instance/logout/{instance}` | no |
| Delete | `DELETE /instance/delete/{instance}` | no |
| Set webhook | `POST /webhook/set/{instance}` | yes, once (idempotent configuration) |
| Send text | `POST /message/sendText/{instance}` | **no** |
| Send file | `POST /message/sendMedia/{instance}` | **no** |
| Send reaction | `POST /message/sendReaction/{instance}` | **no** |
| List reactions | `POST /chat/findMessages/{instance}` | **no** |
| "Typing" | `POST /chat/sendPresence/{instance}` | no |
| Download received media | `POST /chat/getBase64FromMediaMessage/{instance}` | **no** |
| Find contact picture | `POST /chat/findContacts/{instance}` | **no** |
| Fetch current picture URL | `POST /chat/fetchProfilePictureUrl/{instance}` | **no** |
| List contacts (full snapshot) | `POST /chat/findContacts/{instance}` with `{"where": {}}`, response capped at 32 MiB | yes, once |
| Check a number on WhatsApp | `POST /chat/whatsappNumbers/{instance}` | **no** |
| Fetch profile (name, about, business fields) | `POST /chat/fetchProfile/{instance}` | **no** |

Authentication: the key goes only in the `apikey` header. It never appears in an error, `Debug` output or log.

Implemented in the crate: `EvolutionClient` (the operations above) and `WhatsAppEvolution` (the integration in the
`Integration` contract, with sending text, files, presence and health).

**Contacts.** `poph_evolution::contacts` turns Evolution data into the generic `ContactObservation` batch
(`poph_types`): a `contacts.upsert` list becomes address-book observations (a name equal to the contact's own
number becomes `Clear`; a single object and `contacts.update` are ignored), the `findContacts` snapshot becomes
`profile_name` observations, and the on-demand profile fetch becomes a `version: 1` `details` object with only
known keys. Groups, broadcast, newsletter, status and the line's own number are filtered out. The functions are
not wired into the server yet: the contact synchronizer consumes them.

**Number check.** `check_whatsapp_number` sends `POST /chat/whatsappNumbers/{instance}` with
`{"numbers":["<digits>"]}`. Evolution 2.3.8 answers a list with one `OnWhatsAppDto`:
`{"jid":"<normalized>@s.whatsapp.net","exists":true,"number":"<input>"}` or `exists:false`, optionally with `name`
and `lid`. The result has three outcomes: an existing number, a number that does not exist (`exists:false`), and an
unavailable check (`400`, `5xx`, timeout, invalid JSON or an unexpected body). The client returns `Ok` with
`exists:false` only when Evolution says `exists:false`; every other failure is an error, so a technical failure is
never reported as an invalid number. The normalized number comes from the `jid`; the `number` field only repeats
the input and is never used as the key. Brazilian numbers with and without the ninth digit therefore resolve to the
same key. `lid` is kept only when it ends in `@lid`; the literal text `"lid"` that Evolution returns is never
stored. The full number is never logged or added to a metric.

**Profile.** `fetch_contact_profile` sends `POST /chat/fetchProfile/{instance}` with `{"number":"<number>"}` and
reads the response fields `wuid`, `name`, `numberExists`, `status`, `isBusiness`, `email`, `description` and
`website` into `ProfileData` (`status` and `business`). The photo is not taken from this route: the separate
`profile_picture_url` call keeps `POST /chat/fetchProfilePictureUrl/{instance}`. The local simulators
(`scripts/reply-sim.py` and `console/playwright/stubs/evolution.ts`) answer `whatsappNumbers` and `fetchProfile`
with the Evolution 2.3.8 response shapes and answer an unknown route with `404` and `Cannot POST <path>`.

**Presence.** "Typing" and "paused" are the channel's own words: `true` goes out as `composing`, `false` as `paused`
(`POST /chat/sendPresence/{instance}`). Evolution returns no ID for presence, so the call returns `None`. A presence
that Evolution refuses **does not fail the turn**: the error is logged at `debug` and the send continues, because
"typing" is cosmetic and the customer must still get the reply.

## ID of the sent message (MX-40)

The response to a send (`sendText` and `sendMedia`) carries the ID that WhatsApp gave the message. The client reads
the formats Evolution has already used, in this order: `key.id`, `message.key.id`, `id` and `data.key.id` — the first
one that is a non-empty string. There is no synthetic ID: if none comes back, the result is "no id".

- **`EvolutionClient::send_text` and `send_attachment`** return `Option<String>` with that ID.
- **`WhatsAppEvolution::send_with_receipt(OutboundCommand)`** is the receipt path: it delivers text or a file and returns
  the ID; presence returns `None` (Evolution does not return an ID for "typing").
- **The generic channel contract does not change:** `Integration::send_text`/`send_file` still return
  `Result<(), ErrorIntegration>` and discard the ID, because the same contract serves a plugin in an external process,
  which may not return any.
- **What Harness stores:** the WhatsApp output (`crates/poph-server/src/whatsapp_output.rs`) records the ID in
  `outbox.external_message_id` when it confirms the send (migration `0011`). A send that fails, or a channel that
  returns no ID, leaves the column null — and that is not a send error.

Format observed in the test fake (`{"key": {"id": "…"}}`) and in POP Atende's records; the real format of a
production instance is only confirmed with a real number.

## Configuration

- Evolution address (`url_base`, `http://` on the local network or `https://`), instance name and the time limit per
  attempt (default 20 s).
- Key: environment variable `EVOLUTION_API_KEY`. It does not go in the configuration file.
- File cap and store: `[media] max_file_bytes` (default 104,857,600 bytes, 100 MiB) and `[media] backend` (`disk` or `s3`,
  with `[media.s3]` endpoint, region, bucket, prefix and the credential variable names) in
  [`configuration.md`](../reference/configuration.md#conversation-media-media-and-medias3). The key and secret are read
  only from the environment variables named there; never from this file.
- Webhook callback base (`[evolution].webhook_base_url`, optional): the absolute `http://` or `https://` address
  Evolution must call back, with a host and no query, fragment, user information or whitespace; a trailing path is
  allowed. It is validated at startup and an invalid value refuses the configuration. The callback path is
  `/webhook/evolution/{org}/{instance}`. Absent, pairing still works and the pairing and state responses carry
  `inbound: "not_configured"` (see API reference); no webhook is registered.
- Webhook secret: required on every delivery, in the `X-Evolution-Webhook-Secret` header, which Evolution repeats.
  For a channel resolved from the database it is derived, never stored: HMAC-SHA256 keyed from `POPH_CIPHER_KEY`
  under a dedicated label (`poph/evolution/webhook/v1`), over the org id and the integration id. A declared
  instance keeps its own secret from `secret_env` instead. Rotating `POPH_CIPHER_KEY` changes the derived secret;
  the startup re-registration (below) registers the new one with Evolution. Without the cipher key and without a
  declared secret, receiving is off: the callback answers `401` and fails closed, before reading the body.
- Optional counters: `ConfigEvolution::with_metrics` turns on `poph_calls_evolution_total` (one per HTTP request)
  and `poph_errors_evolution_total` (one per request that failed). Refusals made before anything leaves (file above
  the cap, configuration) do not count as calls.

## Inbound modes

`[evolution].inbound` selects how inbound WhatsApp events reach poph. The default is `webhook`; the
alternative is `websocket`. Both modes end in the same processing (the same recording, deduplication and
turn), and a message delivered through both is recorded once.

**When to use the webhook.** Use `webhook` (the default) when Evolution can reach poph over HTTP: poph runs
where Evolution can call back, for example both on the same Compose network, with `[evolution.webhook_base_url]`
set to an address Evolution can open. Evolution then pushes each event to
`POST /webhook/evolution/{org}/{instance}`.

**When to use the websocket.** Use `websocket` when poph cannot be reached from Evolution: rootless Docker
(the container cannot call the host address the operator expects), a laptop, a DHCP address that changes, or
the desktop application. poph then opens an outbound WebSocket to Evolution and receives every instance's
events over that one connection, so nothing has to call poph back:

```toml
[evolution]
url_base = "http://127.0.0.1:18081"
inbound = "websocket"
```

In websocket mode poph registers no webhook and does not change Evolution's webhook configuration. A
previously registered webhook stays enabled until the operator disables it manually; poph deduplicates rows, so
events delivered through both paths are recorded once, but Evolution keeps retrying a failing webhook delivery
up to its retry limit. Disable it at cutover with the Evolution REST call, using the `apikey` header:

```http
POST {url_base}/webhook/set/{instance}
apikey: <EVOLUTION_API_KEY>
Content-Type: application/json

{"webhook":{"enabled":false,"url":"","events":[]}}
```

poph no longer sends that request automatically (at startup, connect or in the background). A
`webhook_base_url` left in the file is accepted and ignored (the server warns once). The connection uses
`EVOLUTION_API_KEY`, as every other Evolution call.

**Evolution settings for websocket mode.** The Evolution process must expose the event socket, in its
environment:

- `WEBSOCKET_ENABLED=true` — the socket is served at all.
- `WEBSOCKET_GLOBAL_EVENTS=true` — global mode: one connection receives the events of every instance.
- `WEBSOCKET_ALLOWED_HOSTS` set to a value that matches no address (for example `none`) — so the socket
  always requires the API key instead of trusting a host.
- `DATABASE_SAVE_DATA_NEW_MESSAGE=true` — Evolution stores the messages poph later reads back for gap
  recovery (below); without it, a message sent while the socket was down is not in Evolution's store.

**Why global mode.** Without it, Evolution creates the event namespace lazily, per instance: poph would have
to connect to each instance's namespace and learn instances as they appear. Global mode gives poph a single
connection with every instance's events, and an event names the instance it belongs to.

**Security note.** The socket is not scoped per instance: any client Evolution accepts on it can read the
events of all instances and call `sendNode` with the same access. Keeping `WEBSOCKET_ALLOWED_HOSTS` matching
no address means a client still needs the API key, but the key is all-or-nothing. Keep Evolution on a private
network, reachable only by poph; do not expose its socket (or its API) to a wider network.

**Gap recovery.** The events sent while the socket is down are gone from the wire, but not from WhatsApp:
Evolution keeps the messages, so poph can read them back. When the connection is (re)established, and then periodically, poph recovers the gap: it
reads Evolution's stored messages in a window ending now, starting at the last message poph recorded for the
instance (or its in-memory last-seen time) minus an overlap, and never older than the lookback below. Each
record goes through the same processing as a live event with source `catchup`, so a message seen live and
again in the window is recorded once. A message older than the lookback is not requested and is not recovered.
The tuning lives in `[evolution.websocket]`:

| Key | Default | Range | Meaning |
|---|---|---|---|
| `catchup_max_lookback_secs` | `21600` (6 h) | 60 to 604800 | Oldest message recovered after a reconnect. |
| `catchup_overlap_secs` | `120` | 0 to 3600, and less than the lookback | Window re-read before the last recorded message, so a message at the boundary is not missed. |
| `catchup_interval_secs` | `600` (10 min) | 60 to 86400 | Interval of the periodic recovery pass while connected. |
| `reconnect_max_backoff_secs` | `30` | 1 to 600 | Cap of the socket reconnect backoff. |

**Switching modes and rollback.** Restarting `poph serve` applies a mode change from `[evolution].inbound`.
Switching to `websocket` does not disable the webhooks registered in webhook mode; the old webhook stays
enabled in Evolution until the operator disables it manually at cutover with the `POST /webhook/set/{instance}`
call above (this stops Evolution's retries and double-delivery attempts; poph deduplicates rows anyway).
Rolling back is the reverse: set `inbound = "webhook"`, keep a reachable `webhook_base_url`, and restart — the
startup re-registration registers the webhook of every resolved instance again, with the current secret, so no
re-pairing is needed. The Evolution environment variables above are harmless in webhook mode.

**Troubleshooting by log line.**

- `source=websocket` (or `source=catchup`, `source=webhook`) on the `WhatsApp message recorded` line tells
  which path delivered a message; `status=duplicate` on the same line means the other path (or a redelivery)
  already recorded it. No `source=websocket` line at all usually means the socket never connected:
  `poph doctor` then shows the `Evolution event socket` check.
- The catch-up summary logged per instance per pass carries the window and the counts `scanned`, `new`,
  `duplicate`, `ignored` and `failed`. A pass with `scanned` greater than zero and `new` zero during an
  outage is normal (everything was already recorded); a warning that Evolution returned no messages while
  poph's last-seen time lies inside the window points at `DATABASE_SAVE_DATA_NEW_MESSAGE` being off, so
  Evolution did not store the messages poph asked back.
- `poph doctor` in websocket mode opens the socket with the configured key (timeout 10 s; the key is never
  printed) and reports one of: `ok: connected ...`; `auth refused` — Evolution refused the key (check
  `EVOLUTION_API_KEY` and the `WEBSOCKET_*` settings); `unreachable` — nothing answered at `url_base`
  (check the address and that Evolution is running); `protocol error` — something answered but did not speak
  the socket protocol (check the address points at Evolution, not at another service).

## Provisioning through the API (G-13)

A WhatsApp integration may carry the Evolution instance name in its own configuration
(`config_json.evolution_instance_name`). The **effective instance name** is resolved in this order:
the configured `evolution_instance_name`, else the name declared for the integration in
`[[evolution.instances]]`, else the derived name `poph-<integration id without hyphens>`. A legacy row
stored with `{}` therefore pairs, receives and sends under its derived name, with no migration.
A configured name must match `[A-Za-z0-9_-]{1,120}` after trimming (`422 invalid_instance_name`), be
unique across all integrations, declared names included (`409 instance_name_taken`), and a name starting
with `poph-` is reserved for the integration that owns that derived name
(`422 instance_name_reserved`).

Creating a `whatsapp` integration with that field makes the server call `POST /instance/create` **before**
the row is stored: an unreachable Evolution answers `503 evolution_unavailable`, a refusal answers
`502 evolution_refused` and no integration is written. Creating again with the same name is idempotent —
Evolution's "already in use" refusal, including the nested `response.message` envelope, is accepted.
Without `[evolution].url_base` or `EVOLUTION_API_KEY` there is no Evolution runtime: the integration is
stored without provisioning (a warning is logged) and the WhatsApp routes answer
`409 whatsapp_not_configured` until the server runs with both. If a runtime exists but no client can be
built for the instance, they answer `503 evolution_unavailable` instead.

Instances the Harness provisions are created with `groupsIgnore: true`, and pairing applies the six
settings fields through `POST /settings/set/{instance}`: `rejectCall: false`, `groupsIgnore: true`,
`alwaysOnline: false`, `readMessages: false`, `readStatus: false` and `syncFullHistory: false`. Groups
are therefore ignored for those instances; the group handling below still applies to a pre-existing or
declared instance that was not provisioned this way.

**No declaration is needed.** A channel created through the API needs no `[[evolution.instances]]`
declaration for pairing, receiving or sending: pairing, state and disconnect resolve the effective name
from the integration, the webhook resolves the channel from the database, and the output loop and the
flow effects resolve it the same way (WA-02, WA-05). A declaration, when present, acts as an override
for the instance name, the secret and the client. Provisioning does not create a declaration.

The administrative routes that create, pair, read state and disconnect are documented in the
[API reference](../reference/api.md#whatsapp-of-the-integration-pairing-state-and-disconnection):
creating the integration provisions the instance, and `POST …/whatsapp/qrcode`,
`GET …/whatsapp/state` and `POST …/whatsapp/disconnect` pair, report and disconnect it.

**Pairing code.** The `qrcode` route accepts an optional `{"number": "<digits>"}` body (10 to 15 digits,
otherwise `422 invalid_number`). With a number, the route deletes and recreates the instance with that
number and asks Evolution to connect with `?number=`, so Evolution can return the 8-character code in
`pairing_code`. When a number was sent and Evolution returns no code, the response carries
`pairing_note: "unavailable"` and the QR fields still apply. The Console keeps the pairing-code field:
it shows the returned code with a copy button, and a refresh that returns no code clears it. The field
was not hidden, because the API path now returns the code from Evolution's create and connect responses.

**Webhook registration.** Every pairing (`qrcode` for a not-yet-connected device) registers the
per-instance webhook — URL, secret header and the events `MESSAGES_UPSERT`, `CONNECTION_UPDATE`,
`QRCODE_UPDATED` and `CONTACTS_UPSERT` — before asking for the QR. At startup, `reconcile_webhooks`
re-registers every resolved channel, so a changed `webhook_base_url` or a rotated `POPH_CIPHER_KEY` is
healed without re-pairing. A registration failure is never silent: at pairing time the route answers
`502 webhook_registration_failed` (with `evolution_status` in `details` when Evolution gave one), and at
startup it is logged as a warning with the registered, not-configured and failed counts. When registration
is not configured (no `webhook_base_url`, no client or no secret), pairing continues and the response
carries `inbound: "not_configured"` instead of `ready`.

**Connected number.** The number Evolution reports for the linked device (`ownerJid`) is mirrored into the
integration configuration as `phone` (digits only) when the webhook reports `connected`, and at startup for
an instance that is already open. The lookup is scoped to the integration's instance with
`GET /instance/fetchInstances?instanceName=<instance>`, with the instance name URL-encoded; an element
without a name is accepted only when the response has exactly one element, and several unnamed elements leave
the number unknown. `state` and `qrcode` keep answering `phone` live; the Console surfaces
that read the stored configuration now show the number instead of "number not registered". The mirror does
not bump the integration version, so an edit the operator already has open keeps its `If-Match`, and the
number is never logged.

## Limits

- **File** (send and download): `[media] max_file_bytes` of the instance (default 104,857,600 bytes, 100 MiB,
  configurable from 1 byte to 104,857,600 bytes; see
  [`configuration.md`](../reference/configuration.md#conversation-media-media-and-medias3)). The cap is checked on
  the real bytes before sending and before decoding; a file of exactly the limit passes and `limit + 1` is refused.
  Media refused on send does not go out; media above the cap on download is recorded as a failed attachment
  (`media_reason = "too_large"`) with its message kept — never as a broken attachment.
- **Memory with the 100 MiB limit:** run `poph` with 2,048 MB and the Evolution container with 1,536 MB. One
  100 MiB file costs several hundred MB inside Evolution (base64 in JSON); with the old 512 MB container a
  single large file could take the whole WhatsApp path down. Transfers above 20 MiB are also serialized
  (one at a time per Evolution server, both directions) so one large file cannot pile up copies.
- **Evolution response**: 1 MB for common responses; for media download, the base64 body needed for the configured
  limit plus the one-megabyte margin. Beyond that, reading stops and the error is `ResponseTooLarge`.
- **Expired media**: Evolution keeps received media for a few days (`ATTACHMENT_DAYS = 4`), then answers the download
  with an error. A download is only treated as expired with a 400/404 response that contains "message not found",
  "media not found", "media not available" or "expired/expirad" (these are the provider's own texts, matched as they
  are). Any other 400 is a common error.
- **Provider error text**: cleaned before it becomes a message. Numbers, JIDs (anything with `@`), any run of 7 or more
  digits and the key itself are removed; the text is cut at 120 characters.
  Limitation: free text without a number (for example, a contact name that the provider echoes) is not detected.
- **Retries**: reads, configuration and media download are retried once on network drop, timeout, 429 or 5xx.
  Media download allows a 600-second attempt with a 960-second budget; the second attempt starts after a short delay.
  Sending is never retried inside the client: the output queue decides later attempts from the error's transient
  marking.

## Incoming messages (webhook, HR-26b)

Public server route, outside `/admin/v1`:

```
POST /webhook/evolution/{org_id}/{instance}
Header: X-Evolution-Webhook-Secret: <instance secret>
```

**Configuration.** The webhook resolves the channel from the database by org and instance: an active
`whatsapp` integration whose effective name (configured, declared or derived, above) matches the URL is
found with no declaration at all, its secret derived from `POPH_CIPHER_KEY` and its media client built
from `[evolution].url_base` and `EVOLUTION_API_KEY`. A declaration in the configuration file (with no
secret inside) still works and overrides the instance name, secret and client for its integration:

```toml
[evolution]
url_base = "http://127.0.0.1:18081"
webhook_base_url = "http://192.168.0.10:7480"   # address Evolution calls back; optional

[[evolution.instances]]
org_id = "<org id>"
instance = "loja"                       # instance name in Evolution
integration_id = "<WhatsApp integration id>"
secret_env = "POPH_EVO_SECRET_STORE"    # name of the variable that holds the secret
```

A declared secret comes only from the environment (`POPH_EVO_SECRET_STORE=...`), read at startup. Without
that variable and without a cipher key to derive one, the instance answers 401 until a secret exists
(the server warns in the log, with the variable's name and not its value). An archived integration does
not resolve: its callbacks answer 404.

**Responses.** Designed for Evolution, which resends 5xx and timeouts (up to 10 times in ~21 min) and does not resend
4xx:

| Situation | Response | Effect |
|---|---|---|
| New message recorded | 200, `situation: new` | inbox, conversation, message and attachments recorded in one transaction |
| Same message again (redelivery) | 200, `situation: duplicate` | returns the same IDs; does not record or download media |
| Connection state (`open`, `close`, QR) | 200, `effect: state` | updates the integration's `connection_state`; the integration's `version` does not change |
| `connecting` state or transient error | 200, `effect: none` | changes nothing |
| Event with no effect (e.g. `send.message`) | 200, `effect: none` | does not record |
| State for an integration that does not exist | 200, `effect: integration_missing` | does not create a row |
| Message typed on the device | 200, `effect: device` | records the message once as `out`/`device`, with no inbox and no outbox row; pauses the AI (`open` → `transferred`, audit `device_takeover`) or records a stale one (`device_message` with `stale: true`); echo guards discard our own sends; a redelivery does not duplicate |
| Missing or wrong secret | 401, `webhook_not_authorized` | does not read the body nor record |
| Instance or org not configured | 404 | — |
| Message for an integration that does not exist or is archived | 404 | does not record (without an owner agent there is no conversation) |
| Body that is not a JSON object | 400 | — |
| Our failure to record (database or blob) | 503, `unavailable` | nothing is left half-done; Evolution resends |

**Messages.** Text and captions become the message text. Every media kind is recorded pending with the message
and then downloaded **server-side** by Harness through Evolution `POST /chat/getBase64FromMediaMessage/{instance}`
(never by the browser and never from a WhatsApp URL), written to the local blob store (by hash, in the org's
folder) and, with `[media] backend = "s3"`, put in the bucket under `<prefix>orgs/<org>/attachments/<sha256>`;
the attachment is stored with `stored_at` when the download completes. Reading (real type from the content,
text extraction in the isolated reader for documents up to 50 MiB; a larger document is stored and marked
`extraction_status = "failed"` with reason `too_large`) and audio transcription run after the download — see
[`inbox.md`](../concepts/inbox.md#66-what-the-assistant-receives-reading-images-and-transcription).

A media failure **does not bring down the message**: the message is always recorded with its caption and a
`pending` attachment first; the download then runs in the background and the attachment becomes `ready`, or
`failed` with `media_reason` `expired`, `too_large`, `download_failed` or `storage_low`. Audio, video and
stickers are downloaded and stored like any other media (audio up to 2:00 is also transcribed when
`[transcription]` is configured — see [`configuration.md`](../reference/configuration.md#audio-transcription-transcription);
with transcription on, those audio bytes leave the server to the configured provider, zero-data-retention only
when `zero_data_retention = true`). Only contacts, locations and polls remain history texts. If the
media store is down the webhook still succeeds and the attachment is recorded with `stored_at = NULL`; the
reconciler uploads it once the store is back. The webhook body's `url`, `directPath`, `mediaKey` and thumbnail are
never persisted or returned, and the media fields and logs never carry the WhatsApp media URL or bucket
credentials; the pre-existing `metadata.remote_jid` is a chat JID, outside that media contract.

**GIFs.** Evolution 2.3.7 forwards the raw Baileys message content (`prepareMessage` only deserializes
buffers), so a customer GIF arrives as `videoMessage` with `gifPlayback: true` and `mimetype:
"video/mp4"`; `ptvMessage` is the round video message (mapped to `video` for download), not a GIF.
The inbound parser marks a `videoMessage` as a GIF when `gifPlayback` is truthy or its `mimetype` is
`image/gif`, never treating ordinary videos or round videos as GIFs. Its descriptor travels in
`event.metadata.media.gif`; when the download completes, the worker calls `poph-extractor prepare-image
gif` (isolated process under the configured memory cap, host `ffmpeg` started with a cleared environment
and `MALLOC_ARENA_MAX=1` so its four internal threads do not reserve four 64 MiB glibc arenas inside the
512 MB default cap) to extract the first frame and stores it as a single-frame
`image/gif`, which the assistant reads as an image with the localized "originally a GIF, first frame
only" context. `ffmpeg` is not bundled: install it at `/usr/bin`, `/usr/local/bin` or
`/opt/homebrew/bin` on the server (and in production images built from `infra/prod/images/poph.Dockerfile`,
which currently installs only `ca-certificates` and `curl`). If the frame cannot be extracted (missing
tool, corrupt input, unsupported codec or too large), the original MP4 is stored as `video` and the
assistant receives the existing video notice;
ordinary videos are untouched. Real GIF images (`imageMessage` with `image/gif`) keep their bytes and
follow the same image path.

**Evolution 2.3.7 measured rule (ARQ-00).** A document sent with `mediatype = "document"` preserves the exact source
bytes and requires `fileName` for base64; an image sent with `mediatype = "image"` is re-encoded to JPEG by
Evolution 2.3.7 and its bytes and size change. Send the file as `document` when the exact bytes matter; the real
download of a document near the 100 MiB limit can fail once or take minutes, hence the 600-second attempt timeout, the
960-second budget and the single retry. The isolated proof exercises these paths with generated fixtures and a
fake Evolution; the live self-chat proof is ARQ-09.

**`fromMe`.** A message with `fromMe = true` is both our own send and what the customer typed on the phone.
`Policy::accept_from_me` (`ChannelConfig::accept_from_me`) is off by default in `poph-evolution`; the server sets it
to true in `process_event` for every WhatsApp integration, so webhook, websocket and catch-up accept it the same
way. Our own send is discarded as echo before anything is recorded, all inside the same write transaction, in
order: the `external_message_id` confirmed when the send was accepted (scoped to the line's integration); a stored
message with the same external id in the same integration; and unresolved sends — `pending`/`sending` text or file
match, `sent` without an id or `sent`/`failed` with more than one attempt when the WhatsApp time P is between 60 s
before `created_at` and 1 h after `COALESCE(sent_at, created_at)`, `notify_whatsapp` flow effects of the same
integration with the same rendered text and window (no peer comparison), and unresolved `@lid` sends across the
whole integration. Ambiguous captionless outgoing media is deferred until the sending receipt resolves; over
websocket an expired deferral schedules a catch-up so the genuine photo is not lost, and nothing pauses before the
doubt is settled.

A message typed on the device enters once as `direction out`, `origin device`, no turn and no `inbox` or `outbox`
row. Unless it is stale, it **pauses the AI** like a Console message: `open` becomes `transferred` (`version + 1`,
`device_takeover` audit with `{"transferred": true, "message_id": …}`), an existing assignee is kept, a closed
conversation reopens as `transferred` unassigned (`reopen` with trigger `device` plus `device_takeover`), a new
conversation is created `transferred`, a personal line gets its active channel owner as assignee, a company line
without assistant keeps assignee and department, and an AI line left unassigned without a department gets the
agent's active handoff or default department. A running turn is not cancelled; a queued customer message ends as
a skipped turn. It never sends push or marks the conversation unread. WhatsApp Business greeting/away messages and
messages sent by another tool through the same number arrive the same way and pause the AI; turn off greeting and
away messages on numbers answered by the AI.

A message is **stale** when P is earlier than an admin `handback`/`close`/`reopen` audit by more than 999 ms, or
when the AI already answered a customer message sent after P. A stale message is recorded without changing status,
assignee, department or version (a closed conversation stays closed) and audits `device_message` with
`{"message_id": …, "stale": true}`. A redelivery of the same external id never pauses again.

**Unsupported content (MX-45).** Audio, video, sticker, contact, location and poll enter as **history text**, with the
fixed notice from `poph_types::UnsupportedContent` (for audio, `[The customer sent an audio, which the system cannot open]`), so the agent knows what happened and can answer; the file itself is not downloaded. The Matrix room shows a
notice in place of that text (`poph_types::MediaOutsideDoScope`). A `fromMe` image or document without caption also
becomes history text (`UnsupportedContent::File`) and unsupported media from the phone keeps its own history text
instead of being ignored; the device path never downloads media and never writes an empty message.

**Group versus person.** In a one-to-one conversation the `peer` is the number, digits only (what Evolution accepts on
send). In a group the `peer` is the full JID (`…@g.us`) and whoever wrote goes in `sender`, so the reply reaches the
group and the turn knows the person.

**Customer name (MX-32).** The name WhatsApp shows is the `pushName` field of the body. It is copied to the event
`metadata` as `push_name`, with the surrounding spaces trimmed. Two cases leave the field out: a group (there the
`pushName` is whoever wrote, not the customer) and a message with `fromMe = true` (that is the name of the instance
owner, not the customer's — the message still enters when the caller accepts `fromMe`, only the name is dropped). An
empty or whitespace-only `pushName` also leaves the field out, instead of recording an empty string.

**Reactions.** A `reactionMessage` inside `messages.upsert` is decided before the `fromMe` gate above, so the
account's own reaction arrives with or without the Matrix module. The parser reads the target key, the emoji
(empty or absent `text` removes), the reactor (account when the envelope is `fromMe`, the contact in a one-to-one
chat, or the group participant matched on the phone or LID form) and `senderTimestampMs` as a number, string or
`{low, high}` object. One reaction per person per message: a newer emoji replaces, an empty one removes, and
many people add up. The webhook applies it in one transaction, answers `200` with effect `reaction`, and never
creates a message, a conversation, an inbox item or a turn; a reaction for a message that has not arrived yet is
kept only when its chat already has a conversation, and attaches when the message is recorded. Duplicates,
reordered and replayed deliveries converge to the same state. Sending goes through `sendReaction` with no retry
and a 10-second limit; the state is persisted only after Evolution confirms it. Reconciliation (`findMessages`
with `messageType=reactionMessage`, both `remoteJid` and `remoteJidAlt`) runs on start, on reconnect and every
60 seconds, only for chats the integration already has a conversation for, and only applies records whose target
is known. The Console contract is in [`inbox.md`](../concepts/inbox.md) §11 and
[`api.md`](../reference/api.md#message-reactions).

**No recognized content.** A vote on a poll, an album or a type of message newer than this code is not a
customer message with content: the webhook answers 200 with no effect and the delivery is not broken by it.

**Conversation.** A message goes to the open or transferred conversation of the same contact, in that integration. If
there is none, a new one opens with the integration's agent and its default department. A transferred conversation
keeps recording, with no reply from the agent (D12).

**Idempotency.** The key is the integration plus the WhatsApp message id. A redelivery returns the same item and
repeats nothing.

**Security.** The event body carries the instance's `apikey`. It is not stored raw, not logged and not returned in the
response. Errors and logs contain only internal ids and categories: no phone number, JID, key or secret. The secret
comparison is in constant time. An **empty configured secret accepts nothing**: with no secret to compare against, the
channel refuses the delivery before reading the body.

**Limits of this stage.**

- An archived integration's state is not checked in the state webhook; the rule "inactive agent stops answering" is
  left for the turn.
- A message for an **inactive** integration is recorded normally (nothing the customer sent is lost); the turn decides
  not to answer.
- The recorded time is the time of receipt, not WhatsApp's `messageTimestamp` (which stays in `event_json` of the inbox).
- Text extracted from PDF/Office is stored already wrapped as untrusted content. The turn must use it as it is, without
  wrapping it again.
- Blob written before the transaction: if the database fails afterwards, a file is left without an attachment row (same
  content, same hash; it is reused on a later delivery).
- Images and PDFs through the webhook are covered end to end in the isolated proof with a fake Evolution and the
  real `poph-extractor`; the extractor must sit next to the `poph` executable (a non-image document above 16 MiB is
  stored without extraction). Office formats use the same intake but are not part of that proof.
- **Not proven with a real number.** The recorded message becomes a turn in `poph serve` (next section) and is
  covered by tests with a fake Evolution and with the body formats captured from Evolution 2.3.7 in the isolated
  environment. Still unproven: the real QR scan linking a phone, and any difference between real inbound and
  outbound payloads and the captured formats. Nothing here claims either.
- **Isolated proof.** `python3 scripts/media-sim.py --binary <poph> --out <dir>` starts a temporary Harness with
  `[media] backend = "s3"` on the test bucket (prefix `sim-<run-id>/`, removed on exit), a fake Evolution, a toggle
  proxy in front of MinIO and a fake LLM, then runs `console/scripts/media-proof.mjs` in the real browser. It covers
  Console files to an internal chat and to WhatsApp, the inbound webhook path, the exact size limit, authorization,
  store outage and reconciliation, Evolution outage, both themes at 1440/768/390/320 and the keyboard path, and
  writes `report.json` and screenshots labelled SIMULATED.

## Output: from the output queue to WhatsApp (HR-26c)

The reply is written by the turn, which **does run in `poph serve`** (see "Turn on the server" below and
[`turn.md`](../concepts/turn.md) §11). It records the agent's message as `out` in
the conversation and enqueues a `text` item (or `file`, for a library file) in the output queue. The consumer lives in
`crates/poph-server/src/whatsapp_output.rs`, runs as a 1 s loop inside `poph serve` (started when an Evolution
runtime or a declared instance exists) and follows these rules:

- **Only picks up what belongs to a resolved WhatsApp channel.** Each item's integration is resolved from the
  database through the same resolver as the webhook (WA-02, WA-05), so a channel created through the API at
  runtime is delivered with no declaration and no restart; flow effects resolve the same way. An item whose
  conversation is from the console, another channel, or an integration that does not resolve (missing or
  archived) stays as it is. It is not marked as a failure.
- **No Evolution client** (no runtime, because `EVOLUTION_API_KEY` is missing from the environment, or no client
  built for the instance), the item stays `pending` and does not use up an attempt. The key is read at server
  startup: after setting the key, `poph serve` must be restarted for the items to go out.
- **Text over 4000 characters** goes out cut, ending in `…`, in a single message. It is not split (POP Atende rule,
  `WHATSAPP_TEXT_LIMIT = 4000`).
- **File** goes out as media, with the content read from the local blob copy of the attachment (or the library
  file). The configured `[media] max_file_bytes` cap is checked before reading/sending: a file above it is refused and
  becomes `failed`; the message and the file stay visible in the Console. A file sent by a human attendant in the
  Console reaches this same outbox as a `file` item with its caption; a file of exactly the limit passes and
  `limit + 1` is refused.
- **Image versus document.** The client sends `mediatype = "image"` when the stored MIME starts with `image/` and
  `document` otherwise, with `mimetype` and `fileName`. Under Evolution 2.3.7 `image` is transcoded to JPEG and is not
  byte-preserving; `document` preserves the exact bytes and requires `fileName` (the ARQ-00 rule above). The Console
  stores and downloads the original source bytes; the transcode applies only to what Evolution delivers to WhatsApp.
- **No retry within an attempt.** Sending text and media makes one request per attempt.
- **Transient failure** (network, 429, 5xx) goes back to the queue with growing waits (500 ms, doubling, cap of 60 s).
  After 8 attempts it becomes `failed` with `sending attempts exhausted`; the message and the file remain in the
  conversation.
- **Definitive failure** (4xx, expired media, file over the cap) goes to `failed` immediately and is not retried. The
  recorded reason already comes without phone number, JID or key. An Evolution outage leaves the item `failed` after
  the retries, never deleting the message or attachment.
- **Repetition between attempts is accepted.** If Evolution receives the message and the response is lost, the next
  attempt may duplicate the message on the customer's WhatsApp. This is the risk accepted in the queue (D11); Evolution
  has no idempotency key to prevent it.
- **Server restart**: items in `sending` are tried again on startup (they are pending).

Limits of this delivery:

- The ID Evolution returns when sending **is recorded**: the consumer confirms the send with
  `confirm_send_with_id`, which stores it in `outbox.external_message_id`, and logs `has_message_id` (true when an
  ID came back). The conversation's `out` line still carries no external ID: it is recorded at turn time, before
  the send. A send that returns no ID leaves the column null and is not an error.
- An archived integration does not resolve, so its items stay pending; the consumer does not otherwise re-check
  the integration status.
- `poph chat` confirms only the items of console conversations (fixed in HR-26f). WhatsApp ones are left for the output
  loop.
- The order between messages of the same conversation can flip when one of them is waiting for a new attempt.

The worker leaves outbox entries for other channels or unconfigured integrations for their own delivery path.
A configured WhatsApp channel with missing credentials also leaves its entries pending. A delivery attempt is
recorded before calling Evolution. If the process stops after that call and before recording success, the pending
delivery may be attempted again on restart. The Evolution client sends only once per recorded attempt.

## Turn on the server (HR-26h)

The message that comes in through the webhook becomes a turn, and the reply goes out through the output queue above.
The loop that reads the input queue, and what happens when the turn does not reply (transferred, integration inactive,
no model key), are in [`turn.md`](../concepts/turn.md), section 11.

A defect in the input (HR-26b) was fixed in this delivery: the input queue stored the channel event, without the
conversation and the message the turn reads. Now the item stores both ids, and the channel event is kept alongside, in
`channel`.

Interval setting: `[turn] dispatch_interval_ms` (default 1000). The related
`[turn] inbound_quiet_ms` (default 0, up to 10000) holds a burst of quick messages until the customer stops
typing, so the burst is answered in a single turn; see the burst paragraph in
[`turn.md`](../concepts/turn.md), section 11.

When the model fails in the middle of a turn, the customer's message is tried again up to 3 times
(`[turn] model_failure_attempts`), with a wait of 30 s and then 120 s (`model_failure_delay_ms`). If all of them fail,
the message is completed with no reply and nothing goes out on WhatsApp. Details in [`turn.md`](../concepts/turn.md), section 11.

## Contact and account avatars

The WhatsApp client also reads contact and account pictures for the Inbox. The refresh worker and the store live in
`poph-server` and `poph-store`; the client calls are owned by this crate.

- **Lookup.** `find_contact_picture(jid)` sends `POST /chat/findContacts/{instance}` with
  `{"where":{"remoteJid":"<jid>"}}`; the body without `where` is never sent. It returns the `profilePicUrl` of the
  row whose `remoteJid` equals the argument, or `null`. `profile_picture_url(jid)` is the live fallback:
  `POST /chat/fetchProfilePictureUrl/{instance}` with `{"number":"<jid>"}` (the full JID is preserved). Both use the
  8 s picture timeout, `RetryPolicy::Never`, and count in the Evolution counters.
- **Stored first.** A refresh uses the stored URL while its `oe` signature is in the future. When the stored URL is
  missing, expired, or the CDN answers `403`, `404` or `410`, the worker makes one live lookup and one retry — never
  a loop and never the same expired URL again. An old signature kept in Evolution's own contact row therefore does
  not keep an old picture alive across cycles.
- **Download.** One CDN `GET` with no cookies, no proxy credentials, no redirects, a 10 s limit and a 256 KiB cap.
  The host must be in `[avatars].download_hosts` (default `pps.whatsapp.net`), `https` is required by default, and
  user information, explicit ports and IP-literal URLs are refused. JPEG, PNG and WebP are accepted only when the
  magic bytes and header dimensions (≤ 1024 × 1024) are valid; the detected type is stored, never the CDN header.
  The bytes go to `<data>/avatars/<org>/<sha256>` (files `0600`, folders `0700`), outside the attachment blob store.
- **When it runs.** A recorded inbound WhatsApp message, a list or detail composition for an item that needs a
  refresh, or a miss on the avatar route. A request never waits for Evolution or the CDN; no timer crawls contacts.
  The worker deduplicates the key for 10 minutes, claims it with a 60 s lease, allows 2 concurrent refreshes globally
  (one per integration), and applies the per-integration minute and day caps.
- **Freshness.** The picture is served for at most `[avatars].max_age_days` (20); from `refresh_after_days` (14) it
  is still shown while a refresh is requested on demand. A failure keeps a still-valid picture and backs off
  15 min → 1 h → 6 h → 24 h; a contact without a picture is remembered as absent for `absent_days` (3). A change on
  WhatsApp can therefore take up to 20 days to appear; `poph avatars purge` followed by a list view refreshes it
  sooner.
- **Privacy.** Logs carry org, integration, kind, outcome code and latency only. Phone numbers, JIDs, picture URLs,
  bytes and hashes with a contact never enter a log or an event payload. The event `conversation.avatar` carries
  `{kind, version}` only.
- **Backup, retention and sweep.** The cache is not part of a backup; history retention does not touch the avatar
  folder or the table. The worker sweeps vanished integrations, keys without a conversation, entries seven days past
  hard expiry and orphan files after a one-hour grace.

The API fields, route, headers and event are in [`api.md`](../reference/api.md#contact-avatars), the settings in
[`configuration.md`](../reference/configuration.md#contact-avatars) and the purge command in
[`retention.md`](../concepts/retention.md#contact-avatars-and-the-cache).

## Isolated proof (SIMULATED)

`python3 scripts/avatars-sim.py --binary <poph> --out <dir>` is the single entrypoint. It starts a temporary Harness
with fresh data and throwaway secrets, a fake Evolution, a fake CDN on localhost and a fake LLM, seeds fictitious
contacts through the real webhook route, drives the real Console in system Chrome through
`console/scripts/avatars-proof.mjs`, then stops every child process and writes `<dir>/report.json`, `harness.log`,
`browser.log` and screenshots labelled SIMULATED. The script runs inside a private Linux user and network namespace:
the Harness, the fakes and Chrome see only loopback, never a real WhatsApp, Facebook or CDN host. The temporary
configuration sets `download_hosts = ["127.0.0.1", "localhost4"]` and `require_https = false`; because the product
refuses IP-literal URLs and explicit ports, the fake Evolution returns URLs whose host is the loopback IPv4 name
`localhost4` (resolved by `/etc/hosts`), and a loopback port 80 forwarder inside the namespace reaches the fake CDN
on `127.0.0.1:18897`. The report records this simulation-only deviation. The proof ages `contact_avatars` timestamps
to exercise the day-14 soft refresh and the day-20 hard expiry without waiting, and changes the fake Evolution
picture to prove that an expired stored URL is never downloaded and that the new picture replaces the old one in
place. The temporary configuration raises only the per-integration quotas (200 per minute, 2,000 per day) so all
fixtures can be seeded in one run; the product defaults remain those of
[`configuration.md`](../reference/configuration.md#contact-avatars).

## What it does not do yet

- **Test with a real number**: not done. The real QR scan, a real inbound message and a real outbound delivery to
  a phone are still unproven; acceptance so far uses a local fake server and an isolated Evolution. Real inbound
  or outbound payload differences from the captured Evolution 2.3.7 formats are likewise unmeasured.
- **Real number and real model**: both ends (input and output) were proven with a fake Evolution and a fake model,
  and the isolated media proof runs the real browser, the real Harness, the real MinIO test bucket and the real
  extractor with a fake Evolution. The proof with a real WhatsApp number and real customer files is still pending
  (ARQ-09).
- **Create instance and pair through the Harness API**: done. Creating a `whatsapp` integration with
  `evolution_instance_name` provisions the instance, and the `qrcode`, `state` and `disconnect` routes pair,
  report and disconnect it (see "Provisioning through the API" above and the
  [API reference](../reference/api.md#whatsapp-of-the-integration-pairing-state-and-disconnection)).
  Disconnect is idempotent — an instance Evolution reports as missing or not connected still ends
  `disconnected` — and deleting the integration logs the device out and deletes the instance.

## Field notes and dependency rationale

**Webhook redelivery.** The webhook records the message in the inbox and only then answers 200; the item is
marked processed when its turn completes, and the unique key (`integration_id`, `external_message_id`) makes a
second delivery harmless without preventing a delivery that failed from being processed later. Redelivery is
therefore welcome: the effect is exactly one turn per message. Whether a real Evolution instance resends after a
5xx is not measured against a real account. To close that measurement, point the webhook at an endpoint that
answers 500 on purpose and count the deliveries of the same `key.id` in the Evolution log. If it does not
redeliver, nothing changes here, because startup dispatch resumes a pending inbox item.

**Long messages.** A text above 4000 characters reaches the customer truncated (see "Output" above). Splitting
it into a sequence of messages would change what the customer sees, so it is a behavior decision for the
maintainer, not a silent change in the client.

**Field notes from operating the client:**

- `sendMedia` goes as multipart file upload to Evolution. For a large file this is still expensive on the
  Evolution side (it re-encodes to base64 in memory): 100 MiB becomes about 140 MB of JSON, which is why the
  container memory recommendation above matters.
- **Rolling back:** lowering `[media] max_file_bytes` or deleting `[transcription]` and restarting the
  Harness is enough; media already stored stays readable. Rolling the Harness binary back to a version
  without these sections requires restoring the previous configuration and database together, because the
  old binary refuses unknown configuration sections.
- `getBase64FromMediaMessage` requires the `data` object from the webhook, not just the id: with the id alone,
  Evolution looks in its own database and answers "Message not found" for media it did not keep.
- `webhook/set` is per instance, with `byEvents: false` and the events `MESSAGES_UPSERT`, `CONNECTION_UPDATE`,
  `QRCODE_UPDATED` and `CONTACTS_UPSERT`. The global webhook stays off: the configuration is always per
  instance, never global.
- The webhook secret travels in the `webhook/set` call itself (`headers`). `EvolutionClient::set_webhook`
  builds that call; the server invokes it through `register_webhook` when pairing starts and through
  `reconcile_webhooks` at startup, never only "when the channel starts".

**Dependencies and why:**

- `reqwest` with the `rustls` feature: the same TLS stack as the LLM client and the Jev client. Evolution
  speaks `http` on the local network and `https` when exposed, and both keep working. Because this feature
  compiles C (`aws-lc-sys`), this crate is out of the host check for aarch64; the ARM verification is the build
  on the ARM64 test machine ([Runbook 9](operations/build-arm64.md)), not a host-side check.
- `base64` 0.22: already in the tree through `rustls`, so depending on it adds nothing new to the lock. It
  encodes the media sent to `sendMedia` and decodes what comes back from `getBase64FromMediaMessage`.
- `regex` 1.x: already in the tree as a transitive dependency. The channel's Markdown conversion uses ported
  rules, and writing those rules by hand would be more fragile than porting the regular expressions.

## How to run the tests

```
cd apps/pop-harness
cargo test -p poph-evolution --locked
cargo test -p poph-server --test integration whatsapp_output:: --locked
cargo test -p poph-server --test integration webhook_evolution:: --locked
cargo test -p poph-server --test integration turn_whatsapp:: --locked
```

The tests use a fake server on `127.0.0.1` with a script of responses. None of them talks to the real Evolution or to a
WhatsApp number. The isolated media proof is one command (MinIO test variables `POPH_TEST_S3_*` loaded at run time):

```
python3 scripts/media-sim.py --binary <poph> --out <dir>
```

It requires the generated fixtures only and never copies real data; it prints a JSON summary and writes `report.json`
and `screenshots/` labelled SIMULATED.

**The one test against the real Evolution** (`crates/poph-evolution/tests/evolution_real.rs`) is `#[ignore]`, so it only
runs when asked, and it needs the address and the key in the environment:

```
POPH_EVOLUTION_REAL_URL=http://127.0.0.1:18081 \
POPH_EVOLUTION_REAL_KEY=... \
  cargo test -p poph-evolution --test evolution_real -- --ignored --nocapture
```

It never touches a WhatsApp number: it creates an instance without pairing a phone, checks the wrong-key error, the
connection state, the QR and the instance list, and deletes the instance at the end even if a check fails. The instance
name carries the current time, so two runs do not collide.

## Message replies (quoting) on WhatsApp

The native manifest declares `capabilities.reply: true`. Reading lives in
`crates/poph-evolution/src/reply_in.rs` (`parse_reply`, pure); writing lives in
`crates/poph-evolution/src/reply_out.rs` (`quoted_json`, `quoted_multipart_fields`). The generic
shapes are `InboundReply`/`OutboundReply` in [`channel-contract.md`](../reference/channel-contract.md).

**Reading.** Webhook, websocket and catch-up deliveries all fill `InboundEvent.reply` through the
same parser. The quote context (`stanzaId`, `participant`, `quotedMessage`) is read from the message
content first — text replies also carry it at `data.contextInfo` in the Evolution webhook, which is
the fallback — after unwrapping ephemeral, view-once (all three variants) and
document-with-caption envelopes, up to eight levels. Without a `stanzaId` there is no reply; an
advertisement reply (`externalAdReply`) without one is likewise ignored. The quoted content is
summarized from `quotedMessage`: plain and extended text, button and list answers as text; image,
video (a GIF by `gifPlayback` or an `image/gif` mime type), push-to-talk video, sticker, audio (a
voice note by its `ptt`/`voice` flag, otherwise a plain audio file) and document with caption,
duration, file name and mime type; location, contact and poll by kind. The thumbnail arrives as a
base64 string, an object indexed by byte offset, or a `{"type":"Buffer"}` object, and is normalized
to a base64 JPEG; over 16 KiB decoded it is dropped alone, and the text is trimmed and cut at 600
characters. `peer` is set only when the quoted message's `remoteJid` differs from this conversation
(so a status quote carries `status@broadcast`); address forms are normalized across phone numbers
and LIDs, keeping the observed form when no alternate exists. `from_account` follows `fromMe` and
the participant forms, and `author_name` comes from `pushName` only for a direct-chat quote by the
contact. A malformed quote payload yields the message without a reply, never an error.

**Writing.** A quote is always sent with its content, never with the id alone — Evolution would
deliver it silently without the quote. The `quoted` object carries `key` (`id`,
`remoteJid`, `participant`) and `message`; `fromMe` is never sent. `remoteJid` is the quoted
message's chat address, falling back to the destination. The participant is the quote's
`author_address`; for a quote sent by the account itself it is the instance owner number's JID, and
an unknown owner number is a transient error (the send retries); in a group with no known
participant no quote is built. Per kind, the message is: text as `conversation`; image, video, GIF,
voice, audio, document and sticker as their media objects with caption, seconds (the duration
rounded up), mime type and thumbnail (`jpegThumbnail`; `pngThumbnail` for stickers; `gifPlayback`
and `ptt` flags where they belong); location, contact, poll and unknown kinds as a text label
("Location", "Contact", "Poll", "Unsupported message"). Text goes out as JSON; files go out as
nested multipart fields (`quoted[key][id]`, `quoted[message][imageMessage][caption]`, and so on):
the same quote as a JSON text field makes Evolution answer 500, and a `fromMe` multipart field
answers 400. The output queue resolves the quoted message's external reference at send time from
the internal id stored on the outbox item, re-resolving on every retry, and marks the stored
delivery `sent` or — when no reference exists and the message went out plain — `skipped`.

The simulator used in tests mirrors those two failures; how a real phone renders the quote is only
provable against a real device and is not claimed here.
