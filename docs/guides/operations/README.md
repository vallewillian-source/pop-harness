# POP Harness: operational runbooks

Step-by-step guides for day-to-day work on an installed app: starting and stopping, upgrading the version,
backing up and restoring an org or the whole server, adding a plugin, calibrating a Jev gate, and operating a
cluster of instances.

Each runbook says when to use it, what has to be ready, the commands, what to check afterwards, what to do if
it fails, and what not to do. When a step was not run in the verification of this page, it is marked
**not verified**, with the reason.

**Verification of this page:** 2026-11-21, on commit `035adbb6`, with the binary built that day. Everything ran
in a throwaway environment at `/tmp/hr58b-run`, with no LLM provider, no real WhatsApp and no embedding model.
The command `poph token global` was **not** run.

Section 6 (cluster and forwarding) was verified later the same day, on the same machine, with two real instances
running the binary from commit `eff9dd1f` (forwarding of HR-50b-2), in `/tmp/hr58b2-run-2`. Same rules: no
`poph token global`, no real WhatsApp, no LLM.

Runbook 2 (installed Docker and Linux package paths) and Runbook 12 (whole-server backup and restore) were
verified on 2026-12-25 at commit `9a1ba165`; their rows in the verification log below record that run. The
2026-11-21 notes for Runbook 2 still describe the source-checkout path kept at the end of that page.

## Before you start

| What | Where it is |
|---|---|
| Program | `target/debug/poph` (built by `cargo build -p poph`) |
| Configuration | the `poph.toml` file given in `--config` (or in the `POPH_CONFIG` variable) |
| Databases | `harness.db` (data) and `rag.db` (search), inside the folder set in `[data] directory` |
| Attachments and model | the `blobs/` and `models/` folders inside the data folder |
| Logs | there is no dedicated log file: the server writes to the terminal (standard error). To run in the background, redirect to a file (see [Runbook 1](start-and-stop.md)) |
| Secrets | only in environment variables, never in `poph.toml`: `POPH_CIPHER_KEY` (required) and the variable named by `llm.key_env` (`LLM_API_KEY` in the examples, required for the agent to answer); `TYPESAFE_API_KEY` (only with Jev on); `EVOLUTION_API_KEY` (only with WhatsApp) |

Example `poph.toml` used in the verification (the default port is 7480; non-default values are not required):

```toml
[server]
address = "127.0.0.1"
port = 18961

[data]
directory = "/tmp/hr58b-run/a/data"

[log]
level = "info"
```

General rules:

- The commands `--offline` and `migrate` write directly to the database. Run them with the server **stopped**
  (`docs/reference/backup-format.md` and `docs/reference/configuration.md` require this; it follows the one-writer-at-a-time rule in
  `docs/reference/data.md`). I did not test these commands with the server running.
- Never put a secret in a file, in a log or in a response. When pasting a command, replace the `<...>` with the
  value stored outside the repository.

---

## Runbooks

- [Runbook 1 — Start and stop](start-and-stop.md)
- [Runbook 2 — Upgrade the version](upgrade.md)
- [Runbook 3 — Back up and restore an org](backup-and-restore.md)
- [Runbook 4 — Add a plugin](add-a-plugin.md)
- [Runbook 5 — Calibrate a Jev gate](calibrate-a-jev-gate.md)
- [Runbook 6 — Cluster and forwarding between instances](cluster-and-forwarding.md)
- [Runbooks 7 and 8 — Install a flow; when a flow does not start](install-a-flow.md)
- [Runbook 9 — Build the ARM64 binary](build-arm64.md)
- [Runbook 10 — Matrix acceptance script](matrix-acceptance.md)
- [Runbook 11 — Automatic close of inactive conversations](auto-close.md)
- [Runbook 12 — Back up and restore the whole server](server-backup.md)

---

## Verification log

| Runbook | Run in this verification | Not verified (reason) |
|---|---|---|
| 1. Start and stop | `doctor` (without and with the test keys), `migrate` (twice), `serve` in the background, `/healthz`, `HTTP 200` on the Console, stop with SIGINT, `doctor` afterwards | production (there is none); port in use (not tested); `kill -9` (not tested) |
| 2. Upgrade (source checkout, 2026-11-21) | `cargo build -p poph`, `migrate` (twice, with the return to "nothing to do") | a real new version (the code was the same); going back with an already migrated database (not tested) |
| 2. Upgrade (installed paths, 2026-12-25) | Docker image upgrade and rollback keeping token and data; x64 package upgrade from schema 44 to 45 with `database backup created before migration` and data preserved; rollback by restoring the pre-upgrade data folder and the previous binary | pruning to the three newest automatic backups; a real `systemctl` install and ARM64 (clean-machine rehearsal) |
| 3. Backup | `backup export` with and without conversations, export without `--overwrite` (refused), `backup import` into a clean installation and again (idempotent), refusal of a cut-off file and of version 99, conflict with another org; HTTP: `GET backup` (200, headers), `POST import` (200 and 409) | integration secret (covered by the repository's tests); reindexing with a model (no model in the verification); 413; 401 and 403 on backup; an org with conversations (the verification org had none) |
| 12. Server backup (2026-12-25) | Docker backup and restore into a fresh project: `poph-data` volume, PostgreSQL dump, Evolution instances/store; token, cipher key, org, assistant, knowledge and test-chat messages preserved; Evolution instance listed after restore; x64 package data archive round trip with file hashes and modes | a real paired WhatsApp session; restore on another host; backups made while the server is running (not supported) |
| 4. Plugin | declare, start, list and detail (`ok`, `unavailable`, 503), `401` without a token | Operation screen in the browser; swapping a plugin (only from the code text); removal |
| 5. Jev gates | `agent show`, `agent update` with `--if-match` (success and conflict), `jev eval g1` and `g5` with the fake Jev | real Jev; effect inside a turn; going back to `{}`; quality measurement |
| 6. Cluster and forwarding | `cluster show`, `cluster check` (valid and with an error), `cluster check --remote` (healthy, instance stopped, divergent map), reload with a valid, invalid and deleted file, `?cluster=true` with and without the parameter, forwarding of an org from another instance (200), `421 map_divergent`, `421 forwarding_loop`, `401` for timestamp, signature and unknown instance, `503 instance_outside` | reload with an org token (403); divergent identity; different secret; HTTPS and separate machines; real SSE and WhatsApp; moving an org with data |

| 9. ARM64 build | nothing (no ARM64 machine in the session) | everything: image build, `build-dist.sh`, the glibc and GCC checks |

Count: about 65 calls between CLI, HTTP and build across runbooks 1 to 5; about 60 commands and HTTP calls in runbook 6.
I did not run `poph token global`.

Some of the commands ran with the binary from 13:29 and some after a `cargo build -p poph` that rebuilt `poph-server`
and `poph`. The HTTP check of the backup and the agent calls were done with the rebuilt binary.
