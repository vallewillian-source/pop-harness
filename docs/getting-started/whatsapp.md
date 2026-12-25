# WhatsApp and n8n

This guide connects a WhatsApp number to POP Harness and shows how to run it beside an Evolution API that
already serves n8n. It covers the two deployment paths: the Evolution API that comes in the POP Harness
Compose package and an Evolution API you run yourself. For the client's routes, payloads, limits and
guarantees, read [WhatsApp through EvolutionAPI](../guides/whatsapp-evolution.md).

## Read this before connecting a number

> **Warning:** the QR code connection uses Evolution API's WhatsApp Web integration (Baileys), which is
> **not Meta's official WhatsApp Business Platform** and is not approved by or affiliated with Meta. WhatsApp
> can restrict or suspend a number connected this way, and the connection can stop working when WhatsApp
> changes. Use a **test or dedicated number**, not the main business number, keep another channel to reach
> customers, and send only a few messages while you confirm it works. Never link the same number in two
> systems at once (for example, n8n and POP Harness).

## How POP Harness uses Evolution API

POP Harness uses [Evolution API](https://github.com/evolution-foundation/evolution-api), an independent
open-source project, to create an instance per WhatsApp channel, receive events and send replies. Evolution
API is distributed under the Apache License 2.0 with additional conditions (see its
[LICENSE](https://github.com/evolution-foundation/evolution-api/blob/2.3.8/LICENSE)); its license asks
projects that use it to show a clear notice that Evolution API is being used, visible to administrators and
reachable from the documentation or settings page. This page is that notice.

Each WhatsApp channel has its own Evolution instance named `poph-<integration id without hyphens>`. When you
connect the channel, POP Harness creates the instance, applies its settings (groups ignored, no call
rejection, no automatic read receipts) and registers a webhook **only on that instance**. It does not read
or change the settings of other instances. Evolution then delivers events to POP Harness at
`/webhook/evolution/<org>/<instance>`.

The facts that affect your choices:

- **Version.** The package pins `evoapicloud/evolution-api:v2.3.8` by digest, with PostgreSQL 17.12, and
  does not follow the `latest` tag. The `latest` line is 2.4.0: without an activated license its routes
  answer `503 LICENSE_REQUIRED`, and POP Harness has **not been tested with 2.4.0**.
- **Telemetry.** Evolution sends telemetry by default: the route called, the API version and the time, to
  `https://log.evolution-api.com/telemetry` (or `TELEMETRY_URL`). It is on when `TELEMETRY_ENABLED` is
  unset or `true`. The package sets `TELEMETRY_ENABLED=false`. A self-hosted Evolution you already run may
  have it on; set `TELEMETRY_ENABLED=false` to turn it off.
- **Global webhook.** In the package, `WEBHOOK_GLOBAL_ENABLED=false`. Keep it `false` when Evolution also
  serves n8n; see [Running next to n8n](#running-next-to-n8n).
- **Delivery window.** In `webhook` mode Evolution retries a failed delivery 10 times with growing waits,
  about 20 minutes in total by default. If POP Harness is down longer than that, a message can be lost.
  The `websocket` alternative recovers up to 6 hours, but it sees events from every instance.

## Path 1 — Evolution API from the package

Use this path when you install POP Harness from the Compose package in `deploy/` and want WhatsApp included.
Only the Harness port is published, on `127.0.0.1:${POPH_PORT:-7480}`; Evolution and PostgreSQL stay on the
internal Compose network with no published port.

You need a test phone with WhatsApp installed and another phone to send a test message. The assistant only
replies if a model provider is configured (`POPH_LLM_URL_BASE`, `POPH_LLM_MODEL`, `LLM_API_KEY`); the
connection and the Console work without it, but no reply is generated.

### 1. Create the environment file

From the package directory (the one that contains `deploy/`):

```bash
bash deploy/init-env.sh
```

The script creates `deploy/.env` with mode `0600`, random `EVOLUTION_API_KEY` and `POSTGRES_PASSWORD`, and
refuses to overwrite an existing file. Never commit or share that file.

Edit `deploy/.env`:

- Add `COMPOSE_PROFILES=whatsapp` to enable the `evolution` and `postgres` services. Without it, Compose
  starts only the Harness.
- Keep `POPH_PORT` (default `7480`) if it is free. The port is published only on `127.0.0.1`.
- Leave the bundled Evolution wiring as it is:
  `POPH_EVOLUTION_URL_BASE=http://evolution:8080`,
  `POPH_EVOLUTION_WEBHOOK_BASE_URL=http://harness:7480`, `POPH_EVOLUTION_INBOUND=webhook`.
- Fill the model provider values when you want the assistant to answer.

### 2. Start the stack

```bash
docker compose -f deploy/compose.yaml up -d
```

Compose reads `deploy/.env` next to the compose file and starts `harness`, `evolution` and `postgres`. Check:

```bash
curl -fsS http://127.0.0.1:7480/healthz
docker compose -f deploy/compose.yaml ps
```

The health response contains `"status":"ok"` and a harness database version greater than zero. The Harness is
healthy and `evolution` and `postgres` are running (PostgreSQL is healthy). Only the Harness port is
published on the host, on `127.0.0.1`; Evolution and PostgreSQL expose their ports only inside the Compose
network. Use your `POPH_PORT` number if you changed it.

### 3. Sign in and connect the number

1. Read the first-access token inside the container. It is a secret; never paste it into chat, an issue or a
   log. The server log prints only the command to read it:

   ```bash
   docker compose -f deploy/compose.yaml exec harness cat /var/lib/poph/first-admin-token
   ```

2. Open `http://127.0.0.1:7480` in a browser and sign in with that token.
3. Open **WhatsApp and channels** and choose **Connect WhatsApp**.
4. Step 1 — **Choose the assistant**: pick the active assistant that answers the number, or choose no
   assistant to receive messages in the inbox without automatic replies.
5. Step 2 — **Connect the device**: scan the QR code with the test phone (WhatsApp → Linked devices → Link a
   device). The QR code rotates on its own about every 20 seconds and the Console keeps the status
   up to date; if it expires, choose **Generate new QR**. If you cannot use the camera, type the phone number
   (digits only, with country code, 10 to 15 digits) to generate a pairing code instead.
6. Wait for **Connected**. The screen also reports when receiving messages is not set up; with the package
   values above it is configured.
7. Step 3 — **Test**: send a real message from another phone to the connected number, or use the simulation
   box (which talks to the assistant only inside the Console and does not go to WhatsApp). A real reply
   needs the model provider. The assistant ignores group messages on instances it created.

What happens in Evolution when you pair: the channel gets its own instance
`poph-<integration id without hyphens>`, and the Harness registers a per-instance webhook with the events
`MESSAGES_UPSERT`, `CONNECTION_UPDATE`, `QRCODE_UPDATED` and `CONTACTS_UPSERT`, the
`X-Evolution-Webhook-Secret` header and the URL `http://harness:7480/webhook/evolution/<org>/<instance>`.
No other instance is created or modified.

### 4. Check the services and the settings

- Harness:

  ```bash
  curl -fsS http://127.0.0.1:7480/healthz
  ```

- Evolution reachable from the Harness over the Compose network:

  ```bash
  docker compose -f deploy/compose.yaml exec harness sh -c 'curl -fsS -H "apikey: $EVOLUTION_API_KEY" http://evolution:8080/'
  ```

  The response is a welcome JSON with `"version":"2.3.8"`. Do not paste a full `GET /instance/fetchInstances`
  response: it contains each instance's token.

- Bundled Evolution still has telemetry and the global webhook off, and stores new messages:

  ```bash
  docker compose -f deploy/compose.yaml exec evolution sh -c 'printf "TELEMETRY_ENABLED=%s\nWEBHOOK_GLOBAL_ENABLED=%s\nDATABASE_SAVE_DATA_NEW_MESSAGE=%s\n" "$TELEMETRY_ENABLED" "$WEBHOOK_GLOBAL_ENABLED" "$DATABASE_SAVE_DATA_NEW_MESSAGE"'
  ```

  The expected output is `false`, `false`, `true`. The local cache is on (`CACHE_LOCAL_ENABLED=true`), so
  the package needs no Redis.

- Inside the Console, **WhatsApp and channels** shows the channel and its status; **Check now** refreshes the
  live state. The API equivalent is documented under
  [pairing, state and disconnection](../reference/api.md#whatsapp-of-the-integration-pairing-state-and-disconnection).

### 5. Restart, stop and persistence

The Compose file uses named volumes declared in `deploy/compose.yaml`:

| Volume | What it keeps |
|---|---|
| `poph-data` | Harness databases, cipher key, conversations and attachments |
| `postgres-data` | Evolution instance rows, webhook settings, messages and contacts |
| `evolution-instances` | Evolution instance files, including authentication state |
| `evolution-store` | Evolution local store and cache |

- Restart one service: `docker compose -f deploy/compose.yaml restart harness` or
  `docker compose -f deploy/compose.yaml restart evolution`.
- Stop without deleting: `docker compose -f deploy/compose.yaml stop`.
- Recreate the containers keeping the volumes: `docker compose -f deploy/compose.yaml down` followed by
  `docker compose -f deploy/compose.yaml up -d`.
- `docker compose -f deploy/compose.yaml down -v` **deletes the volumes** and with them the instance,
  pairing, settings and data; you have to pair again. Back up the volumes before any destructive operation.

The instance, its webhook settings and the Harness channel survive restarts and a `down`/`up` without `-v`.
A real-phone pairing across restart must be confirmed with a test number before production.

### 6. Updating

- **POP Harness:** pull the new image set in `POPH_IMAGE` (or build it) and run
  `docker compose -f deploy/compose.yaml up -d`. The volumes stay.
- **Evolution API:** the image is pinned with a digest. Updating POP Harness does not move Evolution to a new
  version. Change the pinned image only on purpose, after reading the version's license terms and backing up
  the volumes. Keep 2.3.8 for this release: 2.4.0 requires an activated license and is not tested with POP
  Harness.

## Path 2 — your own Evolution API

Use this path when you already run Evolution API (for example, for n8n) and want POP Harness to talk to it.
Keep the bundled `whatsapp` profile off: do not set `COMPOSE_PROFILES=whatsapp` in `deploy/.env` (or remove
it). The Harness service always receives `EVOLUTION_API_KEY`, which Compose requires from `deploy/.env`.

Set these values in `deploy/.env` (or in the environment of the Harness process):

| Variable | What it is |
|---|---|
| `POPH_EVOLUTION_URL_BASE` | Absolute `http://` or `https://` address the Harness uses to call Evolution. On a shared Docker network, use the Evolution service or container name and its port, for example `http://your-evolution:8080`. Inside a container, `127.0.0.1` is the container itself. |
| `POPH_EVOLUTION_WEBHOOK_BASE_URL` | Absolute `http://` or `https://` address Evolution uses to call the Harness, for example `http://harness:7480`. It needs a host and no whitespace, query, fragment or user information; a trailing path is allowed. The callback path is appended: `/webhook/evolution/<org>/<instance>`. |
| `EVOLUTION_API_KEY` | The global API key of your Evolution (`AUTHENTICATION_API_KEY` in its environment). The Harness needs the global key because it creates instances and registers webhooks. It goes only in the `apikey` header and lives in `deploy/.env` (mode `0600`) or the process environment, never in `poph.toml` or a document. |
| `POPH_EVOLUTION_INBOUND` | Keep `webhook` (the default) when Evolution can call the Harness. Use `websocket` only when it cannot; see [Websocket alternative](#websocket-alternative). |

### Share the Docker network

The package's network is named `poph` by default (set by `POPH_NETWORK`; see
[`deploy/.env.example`](../../deploy/.env.example)). Join your Evolution to it in either of these ways:

```bash
docker network connect poph <your-evolution-container>
```

or, in your own Compose file:

```yaml
services:
  your-evolution:
    networks: [poph]

networks:
  poph:
    external: true
```

Then start or recreate the Harness so it reads the new `.env`:

```bash
docker compose -f deploy/compose.yaml up -d
```

`docker compose restart harness` does not reload environment variables changed in `deploy/.env`; `up -d`
recreates the container when the configuration changed. On that shared network, `harness` is the Harness
service name and resolves to the Harness container. If you renamed the service or network, use the names
that resolve there. If your Evolution is outside Docker, it needs private network routing to the Harness
webhook address (or an HTTPS reverse proxy); do not publish plain HTTP directly to the internet.

### What your Evolution must have

- **Reachability in both directions:** the Harness reaches `POPH_EVOLUTION_URL_BASE`, and Evolution reaches
  `POPH_EVOLUTION_WEBHOOK_BASE_URL` and can follow the callback path.
- **The global API key:** the same key used by Evolution Manager and any other client.
- **Message storage:** `DATABASE_SAVE_DATA_NEW_MESSAGE=true`. The package sets it; without it, stale
  metadata reads and websocket gap recovery have nothing to read back.
- **No global webhook:** `WEBHOOK_GLOBAL_ENABLED=false` (see [Running next to n8n](#running-next-to-n8n)).
- **Telemetry choice:** set `TELEMETRY_ENABLED=false` if you do not want Evolution's telemetry. Your
  Evolution may have it on by default.
- **Version:** 2.3.8 is the tested version. 2.4.0 requires license activation (`503 LICENSE_REQUIRED`
  without it) and is not tested with POP Harness.

Check the values your Evolution container is actually running with (never print keys):

```bash
docker inspect <your-evolution-container> \
  --format '{{range .Config.Env}}{{println .}}{{end}}' \
  | grep -E '^(TELEMETRY_ENABLED|WEBHOOK_GLOBAL_ENABLED|DATABASE_SAVE_DATA_NEW_MESSAGE)='
```

Do not print your API keys. If the global webhook is on, check its destination URL in Evolution Manager or
your configuration; do not paste it if it carries a token.

Then sign in to the Console and connect the number as in
[Path 1, step 3](#3-sign-in-and-connect-the-number). The Harness creates its own `poph-<id>` instance in your
Evolution, sets it up and registers its webhook only on that instance; your existing instances keep their
settings.

### Websocket alternative

Use `POPH_EVOLUTION_INBOUND=websocket` only when Evolution cannot reach the Harness (for example, a laptop,
a changing address, or a network that blocks inbound callbacks). In this mode the Harness opens an outbound
WebSocket to Evolution and receives events over it; it registers no webhook and does not change Evolution's
webhook configuration. A webhook registered earlier stays enabled until you disable it manually with
`POST /webhook/set/<instance>`; see [Inbound modes](../guides/whatsapp-evolution.md#inbound-modes).

Evolution must be configured and restarted with:

- `WEBSOCKET_ENABLED=true` — serve the event socket.
- `WEBSOCKET_GLOBAL_EVENTS=true` — one connection receives events from every instance.
- `WEBSOCKET_ALLOWED_HOSTS=none` — require the API key instead of trusting a host.
- `DATABASE_SAVE_DATA_NEW_MESSAGE=true` — store messages so the Harness can recover a gap after a reconnect.

The socket is global: the key that reads it can see the events of **all** instances, including your n8n
instance, and can call `sendNode` with the same access. Keep Evolution on a private network. The default
`webhook` mode is the recommended path for running beside n8n.

## Running next to n8n

The standard path keeps an existing n8n setup working: the Harness creates its own instance and changes
only that instance. The Harness:

- creates the instance named `poph-<integration id without hyphens>` by default when you pair the channel;
- registers the webhook **only on its own instance** (`POST /webhook/set/<instance>`), with the events
  `MESSAGES_UPSERT`, `CONNECTION_UPDATE`, `QRCODE_UPDATED` and `CONTACTS_UPSERT` and the
  `X-Evolution-Webhook-Secret` header;
- re-registers at startup only the instances of its own channels;
- has no field in the Console to choose an existing instance; you do not declare instances to connect a
  channel;
- logs out and deletes its own instance when you delete the channel.

### Situations that break coexistence

| Situation | What happens | How to avoid it |
|---|---|---|
| Inform an existing n8n instance name through the API (`config_json.evolution_instance_name`) | The Harness treats that instance as its own. A disconnected instance is bound to the channel; pairing registers the Harness webhook on it and replaces the webhook n8n used, so n8n stops receiving. Pairing by code (with a phone number) deletes and recreates the instance; deleting the channel logs it out and deletes it. If the existing instance is connected or connecting, binding it is refused with `409`. | Do not set `evolution_instance_name` to an instance that belongs to n8n. Leave it empty so the Harness uses `poph-<id>`, and create a separate instance for each system. This release does not block the field in code; the Console does not offer it. |
| The same phone number linked in both n8n and the Harness | Both instances receive the customer's messages and both can reply, so customers get duplicate or contradictory answers. | Use a separate test or dedicated number for the Harness. Never link the same number to two instances. |
| Evolution with `WEBHOOK_GLOBAL_ENABLED=true` | The global webhook sends events from every instance, including the Harness's `poph-<id>` messages, to its URL. n8n can receive and answer conversations that belong to the Harness. | Check that `WEBHOOK_GLOBAL_ENABLED=false` before connecting. If n8n needs events, give it a per-instance webhook on its own instance. As a temporary fallback, filter by the `instance` field in n8n. |
| Inbound mode `websocket` | Requires changing Evolution variables and restarting it; the key on the global socket sees events from all instances. | Keep `webhook` mode for coexistence. Use `websocket` only when the Harness cannot be reached and you accept that the key sees every instance. |

### Check `WEBHOOK_GLOBAL_ENABLED`

The safe state is `false`. In Evolution API 2.3.8 the global webhook is active only when
`WEBHOOK_GLOBAL_ENABLED=true`; the package sets it explicitly to `false`.

- In the package:

  ```bash
  docker compose -f deploy/compose.yaml exec evolution sh -c 'echo "$WEBHOOK_GLOBAL_ENABLED"'
  ```

  It prints `false`.

- In your own Evolution, inspect the container environment as shown in
  [What your Evolution must have](#what-your-evolution-must-have), or read the deployment configuration or
  Evolution Manager. `true` means the global webhook is active. Also check which `WEBHOOK_GLOBAL_URL` it
  points to, without printing its value if it carries a token.

If your n8n currently depends on the global webhook, do not simply switch it off without moving n8n: create
a per-instance webhook on the n8n instance first, confirm n8n still receives its events, then set
`WEBHOOK_GLOBAL_ENABLED=false` and restart Evolution. Until then, filter n8n by `instance` so it ignores
instances that are not its own.

### The global key

Evolution has one global API key (`AUTHENTICATION_API_KEY`). The Harness needs it to create its instance and
register its webhook; this is the same key n8n and Evolution Manager use. Keep it secret, rotate it
deliberately and update every client that uses it. In `websocket` mode the same key also grants the global
socket and the events of every instance.

### The 20-minute delivery window

In `webhook` mode, if POP Harness does not answer or answers `5xx`, Evolution retries the delivery up to 10
times with exponential backoff. With Evolution's defaults (`WEBHOOK_RETRY_MAX_ATTEMPTS=10`,
`WEBHOOK_RETRY_INITIAL_DELAY_SECONDS=5`, `WEBHOOK_RETRY_MAX_DELAY_SECONDS=300`), that is about **20
minutes**. If the Harness stays down longer than that window, Evolution drops the delivery and the customer
message may be lost. Keep the Harness running while WhatsApp is connected and restart it promptly after
maintenance.

`websocket` mode instead recovers messages from Evolution's store after a reconnect, up to 6 hours
(`catchup_max_lookback_secs = 21600`), provided `DATABASE_SAVE_DATA_NEW_MESSAGE=true`. It is not the
default because it exposes all instances to one key and needs changes and a restart on Evolution.

### Version 2.4.0

The package fixes Evolution API at `v2.3.8`. The `latest` line is 2.4.0, where routes answer
`503 LICENSE_REQUIRED` until a license is activated. POP Harness has not been tested with 2.4.0; if you
already run an activated 2.4.0 and connect the Harness to it, treat that combination as untested, watch the
Harness and Evolution logs, and prefer 2.3.8 for now.

### Inspect instances safely

The Evolution routes `GET /webhook/find/<instance>` and `GET /instance/fetchInstances` return webhook header
values (including secrets) and instance tokens. Before you connect the Harness, capture the webhook settings
of the n8n instance and compare them afterwards; inspect the result locally and redact header values and
tokens before sharing. In the package there is no published Evolution port; run the query from the Harness
container:

```bash
docker compose -f deploy/compose.yaml exec harness \
  sh -c 'curl -fsS -H "apikey: $EVOLUTION_API_KEY" http://evolution:8080/webhook/find/<instance>'
```

With your own Evolution, call the same path under your `POPH_EVOLUTION_URL_BASE` with your `apikey`.

## Troubleshooting

| Symptom | What to check |
|---|---|
| Console shows `whatsapp_not_configured` or connection preparation fails | The Harness has no Evolution runtime. Check `POPH_EVOLUTION_URL_BASE` and `EVOLUTION_API_KEY` in `deploy/.env` and run `docker compose -f deploy/compose.yaml up -d` to recreate the Harness. |
| `evolution_unavailable` or connection refused | The Harness cannot reach Evolution at `POPH_EVOLUTION_URL_BASE`. Confirm both are on the same Docker network (or reachable privately), that the service/container name is right, and that Evolution is running. Test from the Harness container as in [step 4](#4-check-the-services-and-the-settings). |
| `webhook_registration_failed` or `inbound: not_configured` | `POPH_EVOLUTION_WEBHOOK_BASE_URL` is missing or Evolution could not reach it. Set it to an address Evolution can open, restart the Harness with `up -d`, and pair again. |
| `evolution_without_qr` | Evolution answered without a QR code or pairing code. Wait a few seconds, generate a new QR, and check Evolution logs. |
| Console says message receiving is not set up | The server has no `[evolution].webhook_base_url`. For the package, check `POPH_EVOLUTION_WEBHOOK_BASE_URL=http://harness:7480` in `deploy/.env`, run `up -d` and reload the screen. |
| A customer message arrives but no reply | No model provider configured (`turn off: no model endpoint configured`), the assistant is inactive, or the conversation is transferred to a person. Check `POPH_LLM_URL_BASE`, `POPH_LLM_MODEL` and `LLM_API_KEY`. |
| Messages stop after an outage | If the Harness was down longer than about 20 minutes in `webhook` mode, Evolution may have dropped the retries. Check the Harness and Evolution logs and test again. |
| Duplicate replies or n8n answering the wrong conversation | The same number may be linked in two instances, or `WEBHOOK_GLOBAL_ENABLED=true` is sending Harness events to n8n. Follow [Running next to n8n](#running-next-to-n8n). |
| QR code expired or phone cannot connect | Generate a new QR code. Confirm the phone has internet access. |
| WhatsApp restricts the number | Stop sending, keep the number for internal testing only and use another test number. |

## Limitations

- The QR connection is unofficial and not approved by Meta. Meta's official WhatsApp Business Platform is
  not supported by this guide or by the Evolution API integration described here.
- The package path was verified without a real phone: pairing was left pending and no QR code was scanned.
  Pair a test number and exchange a few messages before production, and confirm the pairing survives a
  restart.
- Evolution API 2.4.0 is not tested; the package pins 2.3.8.
- In `webhook` mode, messages that fail delivery for more than about 20 minutes are not retried further and
  can be lost. `websocket` recovers up to 6 hours but exposes events of all instances to one key.
- This release does not prevent binding a disconnected existing instance by API; do not set
  `evolution_instance_name` to an instance that belongs to n8n or another system.
- Large files, media retention and other client limits are described in
  [WhatsApp through EvolutionAPI](../guides/whatsapp-evolution.md#limits).
