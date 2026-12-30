# Install and run the server

> **Note:** version 0.5.0 is not published yet. Until it is, follow the [Quick start](../../README.md#quick-start) to build from source.

This guide installs POP Harness on a Linux server, brings up the Console at `http://127.0.0.1:7480`, configures a
model in the Console, tries the example company (or creates your own) and gets the first answer. It covers Docker
Compose (the main path) and the Linux systemd package, plus updates, full-server backup, an SSH tunnel and HTTPS.
For the desktop app see [the desktop install guide](desktop.md), and for WhatsApp see [WhatsApp and n8n](whatsapp.md). Source files:
[`deploy/compose.yaml`](../../deploy/compose.yaml), [`deploy/Dockerfile`](../../deploy/Dockerfile),
[`deploy/poph.service`](../../deploy/poph.service) and [`scripts/build-dist.sh`](../../scripts/build-dist.sh).

To have an AI agent guide or perform this installation and later operation without a checkout of the
project source, install the [official POP Harness agent skill](https://github.com/vallewillian-source/pop-harness-skills)
with `npx skills add vallewillian-source/pop-harness-skills`. The skill is an agent-side package; the
server itself still comes from one of the paths below.

## Requirements

The first table is measured or declared by the build; the list after it is recommendation, not measurement.

| Item | Value | Source |
|---|---|---|
| OS and architecture | Linux x64 or ARM64. Docker images are built for `linux/amd64` and `linux/arm64`. The package needs Ubuntu 22.04 or Debian 12 (or newer, glibc 2.35+) on x64, and Ubuntu 24.04 or newer (glibc 2.39+) on ARM64, with systemd. | [`deploy/Dockerfile`](../../deploy/Dockerfile), [`scripts/build-dist.sh`](../../scripts/build-dist.sh), [Build the ARM64 binary](../guides/operations/build-arm64.md) |
| CPU (x86-64) | SSE4.2 and AVX. A libvirt VM needs `cpu mode='host-passthrough'` or a CPU model that exposes these flags; the default `qemu64` model stops `poph` with SIGILL. | Clean-machine rehearsal, 2026-12-26 |
| Idle memory, without search model | 48.6–49.7 MiB RSS (49,752–50,880 kB); peak equal to idle. | [Server footprint](../project/measurements/server-footprint.md), measured 2026-12-24 at commit `f08717dc` on Fedora 44 x86_64, Ryzen 5 5600GT |
| Idle memory, with search model | 404.5–406.0 MiB RSS (414,224–415,772 kB); load peak 570.2–572.1 MiB (VmHWM 583,844–585,784 kB); load 0.81–1.36 s and about +425 MB RSS. | [Server footprint](../project/measurements/server-footprint.md), same machine and commit |
| Time to `/healthz` | 130–700 ms from start; first run (database creation) 697 ms, later starts 130–180 ms. | [Server footprint](../project/measurements/server-footprint.md), same machine and commit |
| Server binaries | `poph` 61.9 MiB and `poph-extractor` 4.1 MiB. The x64 package built for this guide (embedded Console) measured 30,257,652 bytes compressed and `poph` 71,625,600 bytes uncompressed at commit `9a1ba165` on Fedora 44 x86_64. | [Server footprint](../project/measurements/server-footprint.md); package measurement of 2026-12-25 |
| Container image size | 284.3 MiB on amd64 and 298.71 MiB on arm64, as reported by the image check on the build runners; `docker image ls` can show a different uncompressed size depending on the image store. | `scripts/image-check.sh`, measured 2026-12-25 |
| Embedding model | 118.1 MB (`model_int8.onnx`) and 9.1 MB (`tokenizer.json`); the Docker image includes them at `/opt/poph/models`, the package downloads them with `poph model install`. | `poph model install` output, 2026-12-25; [Model providers](../guides/model-providers.md) |
| Local model (`qwen3.5:2b`) | Measured machine: 31.2 GiB RAM, Ryzen 5 5600GT, RTX 4060 with 8 GiB VRAM. Model used 2719.6 MiB VRAM; Ollama container working set peaked at 2028–2284 MiB; Harness client peaked at 511.7–543.7 MiB RSS. | [Model providers](../guides/model-providers.md), measured 2026-12-25 at commit `1b8ecc67` |
| Published ports | Compose publishes only `127.0.0.1:${POPH_PORT:-7480}`. Evolution, PostgreSQL and Ollama publish no port. Caddy uses 80/443; SSH uses 22. | [`deploy/compose.yaml`](../../deploy/compose.yaml), [`deploy/Caddyfile.example`](../../deploy/Caddyfile.example) |
| Docker and Compose | Docker Engine with Compose v2+, `git`, `curl` and `tar`. On a clean Ubuntu 24.04 server: `sudo apt-get update && sudo apt-get install -y docker.io docker-compose-v2 git curl && sudo usermod -aG docker "$USER"`; log out and back in (or open a new SSH session) so the `docker` group applies. On other distributions install Docker Engine and the Compose v2 plugin from Docker's packages. Both rootful and rootless Docker work; on rootful Docker the backup helper creates root-owned archives, so run the `chown` shown in [Back up and restore the whole server](../guides/operations/server-backup.md#back-up-a-docker-installation). Verified with rootful Docker 29.1.3 and Compose 2.40.3 on Ubuntu 24.04 (2026-12-26) and rootless Docker 29.10.1 and Compose v5.8.1 on Fedora 44 x86_64 (2026-12-25). | Clean-machine rehearsal, 2026-12-26; verification of this guide, 2026-12-25 |

- **Memory, remote provider (recommendation):** at least 1 GiB RAM for the Harness alone, 2 GiB for headroom; the measured peak with the search model was about 572 MiB and lower RAM was not measured.
- **Memory and GPU, local model (recommendation):** at least 16 GiB RAM and an NVIDIA GPU with at least 8 GiB VRAM, the measured baseline for `qwen3.5:2b`. The `local-model` profile does not reserve a GPU; add a GPU reservation or run Ollama with `--gpus all`. CPU-only inference was not measured and is slower.
- **Disk (recommendation):** at least 1 GiB free before install, plus room for attachments, the three automatic database backups and off-host backups; attachments grow with use on the data folder.
- **Search model:** install it unless you accept that knowledge-base and product search stay off; without it the server starts and answers from instructions and the catalog only.
- **Network:** keep the Harness port on `127.0.0.1`; expose only 80/443 (plus SSH) through Caddy and never publish plain HTTP to the internet.
- **Package verification (Path 2):** `gnupg` (`gpg`), `curl` and `tar`. Minimal Debian 12 cloud images do not install `gnupg`; add `sudo apt-get update && sudo apt-get install -y gnupg` before verifying signatures.

## Path 1 — Docker Compose (recommended)

The default profile runs one service, `harness`; optional profiles add Evolution API and PostgreSQL (`whatsapp`)
or Ollama (`local-model`).

### 1. Get the `deploy/` folder

```bash
git clone --depth 1 --branch v0.5.0 https://github.com/vallewillian-source/pop-harness.git
cd pop-harness
ls -a deploy
```

You should see `Caddyfile.example`, `compose.yaml`, `Dockerfile`, `.env.example`, `init-env.sh` and
`poph.service`. Examples use release `0.5.0`. Compose defaults to
`ghcr.io/vallewillian-source/pop-harness:latest`; pin `POPH_IMAGE=ghcr.io/vallewillian-source/pop-harness:0.5.0`
in `deploy/.env` for a reproducible install (omit the branch to clone `main`).

### 2. Create `deploy/.env`

```bash
bash deploy/init-env.sh
stat -c '%a %n' deploy/.env
```

You should see `Created .../deploy/.env with mode 0600.`, the review message and `600 deploy/.env`. Running it
again exits with code 1 and prints `init-env: .../deploy/.env already exists; refusing to overwrite it.` The
script generates random `EVOLUTION_API_KEY` and `POSTGRES_PASSWORD`; `deploy/.env` is ignored by Git, so never
commit or share it. Starting without it fails with a message pointing to `deploy/init-env.sh`.

### 3. Review `deploy/.env`

Open it in an editor. `POPH_PORT=7480` is the loopback port; change it if 7480 is in use. Add or uncomment
`POPH_IMAGE` to pin a tag. Add `COMPOSE_PROFILES=whatsapp` to enable Evolution API and PostgreSQL (leave it out
for the Harness-only stack). `POPH_LLM_URL_BASE`, `POPH_LLM_MODEL` and `LLM_API_KEY` are an optional fallback for
the model: after signing in, the Console **Connect a model** card saves the same settings in the data folder (see
[Configure the model](#configure-the-model)). Leave them unset to configure from the browser. `POPH_NETWORK` defaults to `poph`; change it if another stack uses
that name. For the bundled `whatsapp` profile leave `POPH_EVOLUTION_URL_BASE=http://evolution:8080`,
`POPH_EVOLUTION_WEBHOOK_BASE_URL=http://harness:7480` and `POPH_EVOLUTION_INBOUND=webhook`.

### 4. Start the stack and check it

```bash
docker compose -f deploy/compose.yaml up -d
docker compose -f deploy/compose.yaml ps
curl -fsS http://127.0.0.1:7480/healthz
```

The first `up` pulls the image. `ps` shows `harness` with `127.0.0.1:7480->7480/tcp` (or your `POPH_PORT`) and
status `Up ... (healthy)`. The health response looks like:

```json
{"status":"ok","version":"0.5.0","uptime_seconds":8,"databases":{"harness":45,"rag":0}}
```

`status: ok` with HTTP 200 means the server is answering; `databases.harness` is the schema version (45 in this
release) and `rag` stays `0` until the search model indexes something. If `ps` shows `health: starting`, wait a
few seconds and check again.

### 5. Read the logs

```bash
docker compose -f deploy/compose.yaml logs harness
```

Expected managed startup lines, with absolute container paths and no secret value:

```text
INFO poph::managed: cipher key created in the data folder path=/var/lib/poph/secrets/cipher.key
WARN poph::managed: first admin token created; read it with the command and remove the file after storing the token path=/var/lib/poph/first-admin-token command=cat /var/lib/poph/first-admin-token
INFO poph::server: server is up address=0.0.0.0:7480
```

The token line appears once; later starts reuse `managed.json` and do not recreate the file. The server binds
`0.0.0.0` inside the container but Compose publishes it only on `127.0.0.1`. `turn off: no model endpoint
configured` is expected until a model is configured in the Console or in the environment.

### Optional: WhatsApp profile

Add `COMPOSE_PROFILES=whatsapp` to `deploy/.env` and run `docker compose -f deploy/compose.yaml up -d`. Compose
starts `harness`, `evolution` and `postgres`; only the Harness port is published. Evolution API 2.3.8 is pinned
by digest, telemetry and the global webhook are off, and its PostgreSQL and Evolution files live on internal
volumes. Follow [WhatsApp and n8n](whatsapp.md) to pair a test number; never paste the token or instance token
into a log or issue.

### Optional: local model profile

Ollama is experimental: no tested local model was reliable on all six measured questions (see
[Configure the model](#configure-the-model)). Start it on the Compose network:

```bash
docker compose -f deploy/compose.yaml --profile local-model up -d
docker compose -f deploy/compose.yaml --profile local-model exec ollama ollama pull qwen3.5:2b
```

Set `OLLAMA_CONTEXT_LENGTH=32768` in `deploy/.env` and run `docker compose -f deploy/compose.yaml up -d` again to
recreate the Harness. Then either connect it in the Console with address `http://ollama:11434/v1`, model
`qwen3.5:2b` and any non-empty key (Ollama ignores the header), or set the same values in `deploy/.env` as a
fallback:

```dotenv
POPH_LLM_URL_BASE=http://ollama:11434/v1
POPH_LLM_MODEL=qwen3.5:2b
LLM_API_KEY=ollama
OLLAMA_CONTEXT_LENGTH=32768
```

Keep `OLLAMA_CONTEXT_LENGTH=32768`: the measured long prompt carried 11,405 tokens and Ollama's default 4096
would truncate it; 32768 covers the prompt plus the 4,096-token output cap. The profile publishes no Ollama port
and reserves no GPU by default; details are in [Model providers](../guides/model-providers.md).

## Path 2 — Linux package with systemd (no Docker)

The package contains the same binaries as the image, the systemd unit, the license and third-party notices. On
ARM64 use Ubuntu 24.04 or newer: the binary needs glibc 2.39 and the C++ runtime of GCC 13 or newer.

### 1. Download and verify the release files

Download from [the repository Releases page](https://github.com/vallewillian-source/pop-harness/releases)
five files: `pop-harness-server-0.5.0-linux-x64.tar.gz` or `...-linux-arm64.tar.gz`, `SHA256SUMS`,
`SHA256SUMS.asc`, `<package>.tar.gz.asc` and the repository public key `pop-harness-release-signing.asc`
(also committed at `keys/pop-harness-release-signing.asc`; if you did not clone the repository, the
`curl` command below fetches it). Verify the signatures and the checksum with the public key:

```bash
VERIFY=$(mktemp -d)
chmod 700 "$VERIFY"
curl -fsSL https://raw.githubusercontent.com/vallewillian-source/pop-harness/main/keys/pop-harness-release-signing.asc \
  -o pop-harness-release-signing.asc
GNUPGHOME="$VERIFY" gpg --batch --import pop-harness-release-signing.asc
GNUPGHOME="$VERIFY" gpg --batch --verify SHA256SUMS.asc SHA256SUMS
GNUPGHOME="$VERIFY" gpg --batch --verify pop-harness-server-0.5.0-linux-x64.tar.gz.asc \
  pop-harness-server-0.5.0-linux-x64.tar.gz
```

You should see `Good signature from "POP Harness Release Signing <vallewillian-source@users.noreply.github.com>"`
and fingerprint `3D7AFBF698C4756187B1607B18EC990C79A08AFB`. The warning that the key is not certified is expected
until you trust it; check the fingerprint instead. Then verify the checksum of your architecture:

```bash
case "$(uname -m)" in x86_64) ARCH=x64 ;; aarch64|arm64) ARCH=arm64 ;; *) echo "unsupported: $(uname -m)"; exit 1 ;; esac
grep "pop-harness-server-0.5.0-linux-${ARCH}.tar.gz$" SHA256SUMS | sha256sum -c -
```

You should see `pop-harness-server-0.5.0-linux-x64.tar.gz: OK` (the `OK` marker may be localized by `sha256sum`).
With both tarballs downloaded, `sha256sum --ignore-missing -c SHA256SUMS` checks both; the unified release
`SHA256SUMS` covers every asset of that version. The release also carries
`pop-harness-server-image-0.5.0.json` with the container image digest and both architecture digests.

### 2. Create the service user and folders

```bash
sudo useradd --system --home-dir /var/lib/poph --shell /usr/sbin/nologin poph
sudo install -d -m 0755 /opt/poph/bin /etc/poph
sudo install -d -o poph -g poph -m 0755 /var/lib/poph
```

You should see no error; `id poph` shows the account and `ls -ld /var/lib/poph` shows `poph poph`. If the user
already exists, `useradd` reports it and the rest is safe to run.

### 3. Extract and verify the package

```bash
tar -xzf pop-harness-server-0.5.0-linux-x64.tar.gz
cd pop-harness-server-0.5.0-linux-x64
ls
sha256sum -c SHA256SUMS
./poph --version
```

You should see `LDD-poph.txt`, `LICENSE`, `README.txt`, `SHA256SUMS`, `poph`, `poph-extractor`, `poph.service`
and `THIRD_PARTY_NOTICES.md`; `sha256sum -c SHA256SUMS` reports OK for each listed file; `./poph --version`
prints `poph 0.5.0`. `./poph-extractor` without arguments prints a JSON usage error with `"ok":false`, which is
expected. `ffmpeg` is optional and only used for WhatsApp GIFs.

### 4. Install the binaries and the service

```bash
sudo install -m 0755 poph poph-extractor /opt/poph/bin/
sudo install -m 0644 poph.service /etc/systemd/system/poph.service
sudo systemctl daemon-reload
sudo systemctl enable --now poph
sudo systemctl status poph --no-pager
```

The status shows `Loaded: loaded (/etc/systemd/system/poph.service; enabled; ...)`, `Active: active (running)`
and a recent line with `server is up address=127.0.0.1:7480`. Follow the log with `journalctl -u poph -f`. The
unit runs `/opt/poph/bin/poph serve --managed` as user `poph` with working directory `/var/lib/poph`, so the
default data folder is `/var/lib/poph/data`: databases, `secrets/cipher.key`, `managed.json`, `first-admin-token`,
cached avatars, attachments and later the search model live there. The log prints paths relative to the working
directory (`data/first-admin-token`). The unit reads the optional `/etc/poph/poph.env` (mode `0600`, owned by
`poph`) for environment variables and the optional `/var/lib/poph/poph.toml` for configuration.

### 5. Check the server

```bash
curl -fsS http://127.0.0.1:7480/healthz
```

You should see `"status":"ok"`, `"version":"0.5.0"` and `"databases":{"harness":45,"rag":0}` or a higher schema.
`curl -fsS http://127.0.0.1:7480/` returns the Console HTML.

### 6. Install the search model (or accept search off)

```bash
cd /var/lib/poph
sudo -u poph /opt/poph/bin/poph model install
sudo systemctl restart poph
```

Run it from `/var/lib/poph` so the model lands in the data folder. You should see:

```text
POP Harness: embedding model installation

Folder: data/models
  model_int8.onnx: downloaded (118.1 MB, sha256 checked)
  tokenizer.json: downloaded (9.1 MB, sha256 checked)

Model ready to use.
```

The files are written to `/var/lib/poph/data/models`; a second run does not download them again. The command
checks the SHA-256 of both files and does not keep partial downloads; if the network fails (for example
`request or response body error`), run the same command again. Without the
model the server still starts and the Console works, but the log warns `base search disabled: embedding model
unavailable at .../data/models` and knowledge-base and product search stay off until you install it and restart.
The Docker image already includes the model at `/opt/poph/models`.

## First access

### Read the first administrator token

On a first start with no managed token, `poph serve --managed` creates a global administrator token
(`pophg_...`), stores its Argon2id hash in `managed.json` (mode `0600`) and writes the plain value to
`first-admin-token` (mode `0600`). The log prints only the path and command, never the token.

- **Docker:** `docker compose -f deploy/compose.yaml exec harness cat /var/lib/poph/first-admin-token`
- **Package:** `sudo cat /var/lib/poph/data/first-admin-token`

The command prints one line starting with `pophg_`. Treat it as a secret; store it in a password manager, not in
chat or a shared log.

### Sign in to the Console

Open `http://127.0.0.1:7480` (for a remote server, open the SSH tunnel in
[Remote access](#remote-access-ssh-tunnel-and-https) first). You should see **Sign in to the Console** with the
field **Installation token**. Paste the token and choose **Sign in**. The Console follows the browser language:
in a Portuguese browser the same sign-in screen and installation-token field appear translated (the labels live
in `console/src/i18n/pt-BR/login.ts`). With no company yet, the next screen offers
the browser setup: **Set up your server** with **Connect a model** if no model is configured (see
[Configure the model](#configure-the-model)), then **Try the example company** or **Start from scratch** (the
**New company** form). An invalid token shows
``Invalid or revoked token. Check with the operations team or generate another one with `poph token`.``; a
stopped instance shows a connection notice.

### Remove the token file and keep access

After storing the token, remove the plain file:

```bash
# Docker
docker compose -f deploy/compose.yaml exec harness rm /var/lib/poph/first-admin-token
# Package
sudo rm /var/lib/poph/data/first-admin-token
```

`poph doctor` warns while the file exists and stops warning after removal:

```bash
# Docker
docker compose -f deploy/compose.yaml exec harness /opt/poph/bin/poph doctor
# Package
cd /var/lib/poph
sudo -u poph /opt/poph/bin/poph doctor
```

Before removal it prints `[warning] first admin token: ... still exists: read it with ... and remove the file
after storing the token`; afterwards the warning is gone (`transcription: off` is expected and does not change
the exit code). The stored token keeps working because its hash stays in `managed.json`.

If the token is lost, create another global token; the command prints the value once and stores only its hash:

```bash
# Docker
docker compose -f deploy/compose.yaml exec harness /opt/poph/bin/poph token global --save --label recovery
docker compose -f deploy/compose.yaml restart harness
# Package
cd /var/lib/poph
sudo -u poph /opt/poph/bin/poph token global --save --label recovery
sudo systemctl restart poph
```

Restart is required to accept the new token; the previous token keeps working and `first-admin-token` is not
recreated. If `managed.json` itself is lost, restore it from
[Back up and restore the whole server](../guides/operations/server-backup.md). If a database exists and neither
`POPH_CIPHER_KEY` nor `secrets/cipher.key` is present, managed mode stops instead of creating a new key; restore
the key file or set the variable.

## Configure the model

The recommended path on a managed server (`poph serve --managed`, the container image and the Linux package) is
the Console: sign in with the global administrator token and use **Connect a model**. The server saves the
settings in `managed.json` inside the data folder, keeps the key encrypted there, never returns it to the
screen, and reloads itself without a terminal restart. The fields already fixed by `poph.toml` or an
environment variable keep priority and appear read-only with their origin. Precedence is: built-in default,
then saved settings, then `poph.toml`, then environment variable (see
[Configuration](../reference/configuration.md)). Every agent uses it unless `[providers.<name>]` is declared in
`poph.toml`. Outside managed mode, or if you prefer files, the environment and `poph.toml` path below still
works.

### Through the browser (recommended)

1. Sign in at `http://127.0.0.1:7480` with the global token. An organization token does not get the model
   setup: the **Connect a model** card is shown only to a global identity.
2. On a new server with no organization, the first screen is **Set up your server** with **Connect a model**. In
   an existing organization, the same card appears at the top of **Home** while no model is configured. Fill
   **Provider address**, **Model** and, when the provider needs one, **API key**; the key field is a password
   field and a saved key is only indicated by its placeholder.
3. Choose **Test**. The server sends one short OpenAI-compatible request with a tool call and answers with a
   stable state: **The model answered and can use tools.** is the full success; **The model answered but did
   not call the tool. Lookups in the knowledge base may fail. Try another model.** means chat works but tools
   do not. `No answer from this address. From a container, 127.0.0.1 is the container itself.` means the
   address did not answer; refused key, missing model and invalid settings have their own messages. A wrong
   address, key or model never saves anything from **Test**.
4. Choose **Save**. The card shows **Applying the change. The server restarts in a few seconds.** and waits
   while the server reloads in-process on the same port (the HTTP can refuse connections for a moment during
   the restart). On success the screen moves to **How do you want to start?** with **Try the example company**
   and **Start from scratch**; if the server rolled the change back, the card shows the reason, and if the
   server does not answer before the deadline, **The server did not come back** offers **Check again**. A
   field coming from `poph.toml` or an environment variable cannot be edited here.

After the model is saved, the first-run screen is **How do you want to start?** with **Try the example company**
and **Start from scratch**; see [First answer in the Console](#first-answer-in-the-console).

Without `--managed` the model routes answer `409 managed_mode_required` and the Console hides the card; use the
environment or `poph.toml` path below. The runs in this guide (Docker Compose and the Linux package) start in
managed mode.

### Through the environment or `poph.toml` (fallback)

Precedence is: built-in default, then `poph.toml`, then environment variable (see
[Configuration](../reference/configuration.md)); fields set there are read-only in the Console.

| Variable | Configuration field | Meaning |
|---|---|---|
| `POPH_LLM_URL_BASE` | `llm.url_base` | OpenAI-compatible base URL, for example `https://openrouter.ai/api/v1` |
| `POPH_LLM_MODEL` | `llm.model` | model name, for example `deepseek/deepseek-v4.1-flash-1214` |
| `LLM_API_KEY` | key named by `llm.key_env` (default `LLM_API_KEY`) | provider API key; only in the environment or `.env`, never in `poph.toml`, a log or a document |

Without a URL and model the server starts and the Console works, but a chat turn fails with `turn off: no model
endpoint configured` and no answer is generated.

#### Common provider (recommended: OpenRouter)

The measured reliable path for this release is OpenRouter with a tool-calling model. In managed mode, enter
`https://openrouter.ai/api/v1`, `deepseek/deepseek-v4.1-flash-1214` and your key in **Connect a model**. As a
fallback, put in `deploy/.env`:

```dotenv
POPH_LLM_URL_BASE=https://openrouter.ai/api/v1
POPH_LLM_MODEL=deepseek/deepseek-v4.1-flash-1214
LLM_API_KEY=<your OpenRouter key>
```

Get a key from [openrouter.ai](https://openrouter.ai/) and keep it only in `deploy/.env` (mode `0600`) or the
environment; never commit it. Apply the fallback with `docker compose -f deploy/compose.yaml up -d`: `up -d`
recreates the Harness when the environment changed, while `restart` does not reload `deploy/.env`. You should
see `Recreate` / `Recreated`, `ps` showing `healthy`, and `/healthz` returning `status: ok`. To confirm the model
loaded:

```bash
curl -fsS -H "Authorization: Bearer <token>" http://127.0.0.1:7480/admin/v1/orgs/<org-id>/capabilities
```

You should see `"llm":{"configured":true,"default_model":"deepseek/deepseek-v4.1-flash-1214"}` and
`"search":{"ready":true}` when the search model is available; the log no longer shows `turn off: no model endpoint
configured`. In the measured probe this model passed 18 of 18 questions and 18 of 18 tool calls over three rounds,
with 85,235 prompt and 2,066 completion tokens (under US$0.002 at the list price on 2026-12-25). The provider guide
recommends `model_turn_refusal = false` in `poph.toml` for OpenRouter; Compose exposes only the three variables
above and a normal user turn worked with the default.

For the Linux package, put the same variables in `/etc/poph/poph.env` (mode `0600`, owned by `poph`) or write
`/var/lib/poph/poph.toml`, then run `sudo systemctl restart poph` and `sudo systemctl status poph --no-pager`:

```toml
[llm]
provider = "openai_compativel"
url_base = "https://openrouter.ai/api/v1"
model = "deepseek/deepseek-v4.1-flash-1214"
key_env = "LLM_API_KEY"
```

Keep the key in `/etc/poph/poph.env` either way. The log should no longer print `turn off: no model endpoint
configured`. The systemd unit reads `/etc/poph/poph.env`; a shell `poph doctor` does not, so confirm from the log
or the Console.

#### Local model (Ollama, experimental)

Ollama runs with the `local-model` profile in [Optional: local model profile](#optional-local-model-profile): in
the Console **Connect a model**, use address `http://ollama:11434/v1`, model `qwen3.5:2b` and any non-empty key,
or set the fallback variables `POPH_LLM_URL_BASE=http://ollama:11434/v1`, `POPH_LLM_MODEL=qwen3.5:2b`,
`LLM_API_KEY=ollama` and `OLLAMA_CONTEXT_LENGTH=32768`, then run `up -d`; outside Compose use
`url_base = "http://127.0.0.1:11434/v1"`.

**Measured result:** neither tested local model was reliable across all six questions. `qwen3.5:2b` passed 13 of
18 runs and called the right tool in 18 of 18, but failed the off-topic check in 2 of 3 rounds and answered in
Portuguese instead of Italian in all 3 language rounds; `qwen3.5:0.8b` passed 10 of 18 and 14 of 18 tool checks.
Use a common provider for a reliable launch; full tables and context-length measurement are in
[Model providers](../guides/model-providers.md).

## First answer in the Console

### Guided path: the example company

1. **Connect the model.** Follow [Through the browser](#through-the-browser-recommended) until the model is
   saved.
2. **Choose Try the example company.** The server creates **Aurora Bikes Store**, a fictional store with one
   assistant (**Ava**), articles, products and three suggested questions, and the Console opens Ava's **Test**
   tab directly. If the store already exists nothing is duplicated; it opens the same one. When the embedding
   model is not installed the test tab shows **Search index pending** and the `poph kb reindex` /
   `poph product reindex` commands to run later.
3. **Send a suggested question.** The three questions appear in order above the composer (one answered by an
   article, one by a product and one that asks for a person). Click one or press Enter on it; the Console opens
   a test conversation when none is open and sends it as a customer. The assistant's answer appears in the
   conversation.
4. **See why.** In the Test tab the answer has **Why →** (or **See why (turn N)**), opening the recorded
   sources, tools and timings for that turn. Inbox conversations do not show this panel.
5. **Delete the example when done.** In **Companies**, open the **Actions** menu of **Aurora Bikes Store** and
   choose **Delete** (type the name; the extra confirmation uses `force`).

### From scratch: your own company

1. **Choose Start from scratch.** On the first-run screen it opens the current **New company** form; on
   Home of an organization without an assistant it opens the assistant wizard (the wizard starts in the
   Console's current language). If you configured the model through the fallback instead, the first screen is
   still the empty Companies list.
2. **Create the company.** On the empty Companies screen choose **Create first company** (or **New company**),
   enter a name and save. The Console opens Home with the steps **Company**, **Assistant**, **Knowledge**,
   **Channel** and **Test**; Company is done.
3. **Create the assistant.** Choose **Create assistant** (or **New assistant** on the Agents screen). The
   wizard has four steps: **Identity** (name, role, default department, with **New department** if needed),
   **How it speaks** (Clinic, Store or Services template, or **From scratch**; what it does, what it does not
   do, tone, reply language), **What it knows** (tick knowledge groups; more can be added later) and **Review
   and create**. Choose **Create and test** to create it active and open the Test tab, or **Create assistant**.
   Without a model, the review warns **Connect the AI to test**; return to
   [Configure the model](#configure-the-model).
4. **Add knowledge.** Open **What it knows** → **Add knowledge** → **Create empty group** (or **Link existing
   group**), enter a group name and save. Open the group, choose **New snippet**, write a title and a complete
   answer of up to 1,000 characters and save. The group is linked to the assistant and indexed; **Search
   updated** or **Reindex** appears when the index needs a refresh. Without the embedding model the tab warns
   that indexing is unavailable and answers come from instructions and the model only.
5. **Test the answer.** Open **Test** → **New conversation**, type a customer question (**Write a message as
   if you were a customer…**) and choose **Send**. While the turn runs you see **Thinking…** and **Sandbox ·
   Not sent to the customer**. The agent balloon shows the model's answer; when knowledge was used it shows
   **Consulted N snippet**, and **Answer completed in …** appears under the turn. **Why →** opens the reason
   panel with sources, tools and timings.

With a snippet such as *Shipping policy — Orders ship within 2 business days.* and the question *When do
orders ship?*, the answer shows **Consulted 1 snippet**. Without a model the turn ends with **The assistant
could not answer**; a wrong key or unreachable endpoint fails with the provider error in **Why →**.

## Update and back up

- For a new version, follow [Upgrade the version](../guides/operations/upgrade.md): both paths keep the data, and managed mode takes a coherent database backup before migrating and keeps the three newest backups.
- For a full installation copy (cipher key, `managed.json`, PostgreSQL and Evolution volumes), follow [Back up and restore the whole server](../guides/operations/server-backup.md). The org-level API/CLI is a different operation: [Back up and restore an org](../guides/operations/backup-and-restore.md). Server destinations are listed in [Data egress](../concepts/data-egress.md).

## Remote access: SSH tunnel and HTTPS

The Harness listens on loopback only (`127.0.0.1:7480`). Use one of these ways to reach it from your computer.

### SSH tunnel

```bash
ssh -N -L 7480:127.0.0.1:7480 user@server-address
```

Keep the terminal open and browse `http://127.0.0.1:7480`; you should see the same Console login screen as on the
server. If local port 7480 is in use, pick another local port, for example
`ssh -N -L 17480:127.0.0.1:7480 user@server-address` and open `http://127.0.0.1:17480`. If you changed `POPH_PORT`, use that
port after `127.0.0.1:` on the server side. SSH encrypts the traffic and needs no open Harness port on the firewall.

### HTTPS with Caddy

Point a DNS name (A/AAAA record) at the server, install Caddy 2, and copy
[`deploy/Caddyfile.example`](../../deploy/Caddyfile.example) to Caddy's configuration, replacing
`harness.example.com` with your DNS name. The example sets `encode zstd gzip`, proxies to `127.0.0.1:7480` and
forwards `Host`, `X-Real-IP`, `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Host` and the WebSocket
`Upgrade`/`Connection` headers. Reload or restart Caddy: it obtains and renews the TLS certificate automatically,
redirects HTTP to HTTPS and proxies to the Harness. Open `https://harness.example.com`; you should see the Console
login with a valid certificate, `curl -fsS https://harness.example.com/healthz` returns `{"status":"ok",...}`, and
a test chat answer streams correctly. If Caddy runs in a container, put it on the same Compose network and use
`reverse_proxy harness:7480`.

Allow inbound 80/tcp and 443/tcp (and SSH 22/tcp) in the firewall; keep 7480 closed to the internet.
`docker compose -f deploy/compose.yaml ps` confirms the Harness port is bound to `127.0.0.1` only. Never expose
`poph` directly on the internet without TLS.

## Limitations

- **Verification environment:** on 2026-12-25 at commit `9a1ba165`, the Docker path ran end to end on Fedora 44 x86_64 with rootless Docker 29.10.1 and Compose v5.8.1 (init-env, start, health, first access, model configuration, first answer, upgrade and rollback, full backup and restore with PostgreSQL and Evolution volumes, an SSH tunnel through a temporary local sshd and a Caddy reverse proxy with an internal TLS certificate). The x64 package was built, checksummed, run in managed mode from a temporary folder, its search model installed and upgraded over a schema-44 data folder with automatic backup; signatures were verified against a workflow artifact with the repository public key.
- **Clean-machine rehearsal (2026-12-25/26):** starting from `2430fbe5`, the guide was followed on fresh machines: Docker Compose on Ubuntu 24.04 x64 (first answer and the Why panel, restart, full backup and restore, upgrade from 0.1.0 and a schema 44 to 45 migration with automatic backup); the Linux package on Debian 12 x64 with a real `systemctl enable --now poph` (search model install, first access, model test and save in the browser, first answer and the Why panel, restart, backup and restore, upgrade from 0.1.0); and the ARM64 package on `ubuntu-24.04-arm` with a real `systemctl enable --now poph` (health, search model install, token login through the API, `poph doctor` and restart). The image was loaded from a local tar and the package and signatures came from a workflow artifact because 0.5.0 is not published; the rehearsal report is kept outside this repository.
- **Not proved here:** a download without an account from the published image or Release (to repeat in the publication task); configuring the model in a browser and a real first answer on ARM64; upgrade, backup and restore on ARM64; WhatsApp on ARM64 (no real QR pairing was repeated for this page; see [WhatsApp and n8n](whatsapp.md)); and a public ACME certificate for a real DNS name (the Caddyfile example was validated with `caddy validate`; the proxy was exercised with an internal certificate).
- **PostgreSQL restore** was verified into a fresh database from the dump; do not load it into a database that already has tables.
- **Local models:** only `qwen3.5:2b` and `qwen3.5:0.8b` were measured; neither was reliable on all six questions, and `qwen3.5:4b`, `qwen3.5:9b` and CPU-only inference were not measured.
- **Model configuration:** the browser **Connect a model** path and the example company screen work on managed servers (`poph serve --managed`, used by both paths below); without `--managed` the instance-model routes answer `409 managed_mode_required` and the model comes from `.env`/environment or `poph.toml`. A pending search index in the example company is a warning with the CLI commands, without a reindex button. No real QR pairing was repeated for this page; see [WhatsApp and n8n](whatsapp.md).
