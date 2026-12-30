# POP Harness: what leaves the server

What leaves a POP Harness server is defined by its configuration: the server carries no telemetry or
analytics, and its only request on its own initiative is the daily update check described below, which
can be turned off. This page lists every destination the code can contact, what goes there, when, and the
exact setting that turns each one off, for an operator who has to answer "what data leaves this machine,
and to whom".

## Destinations

| Destination | What goes | When | How to turn it off |
|---|---|---|---|
| Configured language-model endpoint (`llm.url_base`, or `providers.<name>.url_base` for a named provider) | Chat-completion requests: conversation, instructions, knowledge-base excerpts, products and images, as the turn composed them | Whenever the agent answers a turn | Clear both `llm.url_base` and `llm.model` (the environment variables `POPH_LLM_URL_BASE` and `POPH_LLM_MODEL` count as empty when unset): the instance becomes unconfigured and turns are refused. For a named provider, remove its `[providers.<name>]` section |
| Transcription endpoint (`transcription.url_base`) | The audio file, posted to `<url_base>/audio/transcriptions` | Only when a `[transcription]` section exists and an audio message within `transcription.max_seconds` arrives | Remove the `[transcription]` section (absent means disabled). The key comes from the variable named by `transcription.key_env` (default `OPENROUTER_API_KEY`) |
| Evolution API (`evolution.url_base`) | WhatsApp messages and files to send, instance management calls; in `websocket` inbound mode, the server opens the WebSocket that receives events (in `webhook` mode Evolution calls the server instead) | Only when an `[evolution]` section is configured | Remove the section, or leave `POPH_EVOLUTION_URL_BASE` empty (an empty variable counts as absent and creates no section) |
| WhatsApp picture CDN (`pps.whatsapp.net`, the default of `avatars.download_hosts`) | A GET request for the contact picture URL itself (host allowlist, size cap, no conversation content) | Only with Evolution configured and an avatar refresh due (soft window 14 days, hard validity 20) | Set `[avatars] enabled = false` (default `true`) to stop the refresh worker; the host list itself is `avatars.download_hosts` |
| Hugging Face (`huggingface.co`) | Download requests (GET) for the embedding model and tokenizer files | Only when the operator runs `poph model install` in the non-Docker package. The Docker image downloads the same files at image build time, on the build machine, never at runtime | Do not run the command. Nothing downloads during a turn: a missing or wrong-hash model stops startup with instructions, and a file that already matches its sha256 is not downloaded again |
| Jev (`api.typesafe.ai`, the default of `jev.url_base`; `POST <url_base>/v1/systemone`) | Capped conversation text and the gate questions with their options (caps in [Jev](jev.md)) | Only with `jev.active = true` and a gate that applies to the turn | `jev.active = false` (the default), or `POPH_JEV_ACTIVE=false`. The key is read only from `TYPESAFE_API_KEY` |
| Matrix homeserver (`matrix.homeserver_url`) | Mirrored messages and media, room and space operations, virtual-user calls against the configured Synapse | Only with `[matrix] enabled = true` | `enabled = false` (the default) or remove the `[matrix]` section; with the module off, none of it loads |
| S3 or MinIO store (`media.s3.endpoint`, bucket `media.s3.bucket`) | Conversation files (`put`/`get`/`exists`/`delete`), SigV4-signed with the configured credentials | Only with `[media] backend = "s3"` | `backend = "disk"` (the default), which keeps the local copy as the store |
| Browser Web Push endpoint (the subscription URL the browser registered) | An encrypted notification POST to that stored endpoint | Only when the three VAPID variables are set together, a browser is subscribed, and a notifiable event happens | Unset `POPH_VAPID_PRIVATE_KEY`, `POPH_VAPID_PUBLIC_KEY` and `POPH_VAPID_SUBJECT`: with any of them absent, Web Push is not configured and nothing is sent |
| HTTP tool services (`http_tools."<organization>".<tool>` `url`) | A JSON POST/PUT/PATCH/GET/DELETE with turn context ids and the model's arguments | Only when the tool is declared, the agent enables the same name, and the model calls it | Remove the tool's declaration from `poph.toml` |
| HTTP effect services (`http_effects."<organization>".sync_calendar` `url`) | The Case calendar effect (POST, at most 16 KiB, `Idempotency-Key` header) | Only when declared for the organization; a missing declaration, kind or credential leaves the effect `pending` and sends nothing | Remove the `[http_effects...]` entry |
| Other Harness instances (`cluster.toml` `[[instances]]` `url`) | Forwarded admin, webhook and live-chat requests, cluster health checks, and the cross-instance org listing | Only with a `cluster.toml` that declares peers; single-instance mode sends nothing | Remove `cluster.toml` (or run the single-instance map): no peers, no forwarding |
| External identity key set (`auth.external.jwks_url`) | A GET of the public JWKS document (no user data); the result is cached and refetched at most once per unknown key id, throttled | Only when `[auth] mode` is `external` or `token+external` and `jwks_url` is set instead of `jwks_file` | Use `jwks_file` (a local file) instead of `jwks_url`, or return `[auth] mode` to the default `token` |
| GitHub public release file (`github.com`, `.../releases/latest/download/update.json`) | A plain `GET` of the fixed public file: no installed version, installation name, usage or other identification; only normal HTTP access, so GitHub sees the IP address | At most once per 24 hours by `poph serve` (cached with its timestamp in `<data>/update-check.json`); off by default when `auth.pop_auth = true` | `POPH_UPDATE_CHECK=false` or `[update_check] enabled = false` |

Every setting named above is documented with its rules in
[Configuration](../reference/configuration.md); the WhatsApp rows in
[WhatsApp through EvolutionAPI](../guides/whatsapp-evolution.md), the Jev row in [Jev](jev.md),
the cluster row in [Cluster](cluster.md) and the JWKS row in [API](../reference/api.md).

Two neighbours that are not server egress, so nobody has to guess:

- **Integration plugins** (`[[plugins.integrations]] program`) are local programs the operator installed.
  The server talks to them over stdio; whatever a plugin does with the network afterwards is the
  plugin's own behaviour, not the server's. Remove the declaration to stop the server from starting it.
- **Reader-side fetches**: the Console is served by the binary itself, but a configured `ui.logo_url`,
  `ui.help.url` or `ui.links` entry is fetched by the reader's browser, not by the server.

## The Evolution telemetry exception

The bundled Compose package sets `TELEMETRY_ENABLED=false` on its Evolution container, so the package's
Evolution sends no telemetry. That switch is Evolution's, not the Harness's: with your own Evolution API
instance, its factory default ships telemetry on (route called, version and time to
`log.evolution-api.com`), and turning it off is an Evolution configuration change on that instance.

## How this was verified

On 2026-12-25, at commit `1b8ecc6`, the Docker package (`deploy/Dockerfile` and `deploy/compose.yaml`,
built locally) was observed from outside the harness container with metadata-only observers: a DNS logger
sidecar recording query names, a poller sharing the harness network namespace and recording each new
remote `ip:port`, and a local fake model endpoint recording request metadata (path, message count and
roles, never content). No payload was captured.

- **Idle** (no model endpoint, no Evolution, Jev off, Matrix off): no DNS query and no remote connection
  in a 180-second window; the only sockets were the listen socket and the loopback healthcheck.
- **In use** (fake model endpoint on the Compose network, one site conversation answered through the
  Admin API): the turn succeeded and the only remote endpoint contacted was the configured model
  endpoint. With `jev.active` on but no gate applicable (a fresh organization with no knowledge base or
  catalogue), no Jev request was sent.

Paths that only exist when configured (Evolution, Matrix, S3, transcription, cluster peers, JWKS, Web
Push, HTTP tools and effects) were verified in the code for this page, not exercised over the wire.

The capture above predates the daily update check: it observed an older build without that request. The
traffic of the update check, with the check on and off, is the subject of the follow-up traffic test.

## Limitations

- Docker's embedded DNS answers Compose service names inside the network without forwarding them to the
  logger, so service-name lookups do not appear in the DNS log; the connection poller and the receiving
  side's log covered that blind spot in the capture above.
- The 1-second connection poller can miss an extremely short connection that leaves no socket state;
  observed connections lingered in `TIME_WAIT`, which the poller did see.
- The capture ran the package's default configuration plus a fake model endpoint. A destination that
  only appears under a configuration nobody enabled here (for example a named provider's endpoint) is
  documented from the code, and its row above is the contract to hold it to.
- Docker itself (image pulls, the daemon) and the operator's own reverse proxy are outside this page:
  they are not the server's behaviour, and their traffic is not listed.
