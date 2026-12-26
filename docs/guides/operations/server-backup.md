# Back up and restore the whole server

This runbook copies an entire POP Harness installation — the Harness data folder, the cipher key, the managed
tokens, the PostgreSQL database and the Evolution volumes — and restores it. Use it before an update or a move,
and to recover a failed installation. It is not the same as [Back up and restore an org](backup-and-restore.md):
that page exports one organization through the API or CLI (`poph backup export`), without administration tokens
or the cipher key, and cannot restore the whole server.

**When to use:** before updating, moving to another machine, or testing a restore. Keep one copy off the host.

**Before you start:** read the security warning at the end of this page; a backup contains secrets and customer
data.

## What the backup contains

| Part | Where it lives | Why it matters |
|---|---|---|
| Harness data folder | Docker volume `poph_poph-data` at `/var/lib/poph` (if you use the default Compose project name); package folder `/var/lib/poph/data` (the default `data.directory` under the working directory `/var/lib/poph`). | `harness.db` holds organizations, agents, instructions, knowledge, conversations, messages, turns and cases; `rag.db` holds the search index (rebuildable with `poph kb reindex`, but included); `blobs/` holds attachments and the file library when present; `avatars/` holds cached pictures; `secrets/cipher.key` decrypts stored integration secrets; `managed.json` holds the Argon2id hashes of the administrator tokens; `first-admin-token` holds the plain first token while it exists; `backups/` holds the automatic pre-migration copies; the package also has `models/` (the search model, re-downloadable with `poph model install`). |
| Configuration and secrets | Docker: `deploy/.env`. Package: `/etc/poph/poph.env` and optional `/var/lib/poph/poph.toml`. | `deploy/.env` holds the generated `EVOLUTION_API_KEY` and `POSTGRES_PASSWORD`, which Evolution and PostgreSQL expect, plus your model `LLM_API_KEY`. Losing them breaks Evolution's database login or the model. |
| PostgreSQL volume | Volume `poph_postgres-data`, dumped with `pg_dump -U evolution -d evolution`. | Evolution instance rows, webhook settings, messages and contacts. The logical dump is safer than copying the live volume. |
| Evolution volumes | `poph_evolution-instances` and `poph_evolution-store`. | Instance files and authentication state (`instances`) and the local cache (`store`). Include them so a paired number can be restored without pairing again. |

With the default Compose project name (`name: poph` in `deploy/compose.yaml`), the volume names are
`poph_poph-data`, `poph_postgres-data`, `poph_evolution-instances` and `poph_evolution-store`. If you started
Compose with another project name (`-p` or `COMPOSE_PROJECT_NAME`), the prefix changes; confirm with
`docker volume ls --filter label=com.docker.compose.project=<project>`. Without `secrets/cipher.key` stored
secrets cannot be decrypted, and without `managed.json` the administrator tokens are gone and a new
`first-admin-token` appears on the next start.

## Stop writes before copying

SQLite databases must not be copied while the server is writing. Stop the Harness — and Evolution — before
copying: **Docker** `docker compose -f deploy/compose.yaml stop harness evolution` leaves PostgreSQL running for
`pg_dump`, then `docker compose -f deploy/compose.yaml stop` stops the rest; do not use `down -v`, which removes
the volumes. **Package:** `sudo systemctl stop poph`. Start again with `docker compose -f deploy/compose.yaml up -d`
or `sudo systemctl start poph` after the copy.

## Back up a Docker installation

From the repository folder (the one containing `deploy/`), with the stack stopped as described above. The
`tar` helpers run as `--user 0:0`: with rootful Docker the archives belong to `root`, so `chown` returns them
to your user before `chmod`, `ls` and `tar -tzf`; with rootless Docker they already belong to you.

```bash
umask 077
BACKUP="$HOME/poph-backup-$(date +%Y%m%d-%H%M%S)"
install -d -m 700 "$BACKUP"

docker compose -f deploy/compose.yaml stop harness evolution
docker compose -f deploy/compose.yaml exec -T postgres pg_dump -U evolution -d evolution \
  | gzip > "$BACKUP/evolution-postgres.sql.gz"
docker compose -f deploy/compose.yaml stop

docker compose -f deploy/compose.yaml run --rm --no-deps --user 0:0 \
  -v "$BACKUP:/backup" --entrypoint tar harness \
  -czf /backup/poph-data.tar.gz -C /var/lib/poph .

docker compose -f deploy/compose.yaml run --rm --no-deps --user 0:0 \
  -v "$BACKUP:/backup" --entrypoint tar evolution \
  -czf /backup/evolution-instances.tar.gz -C /evolution/instances .

docker compose -f deploy/compose.yaml run --rm --no-deps --user 0:0 \
  -v "$BACKUP:/backup" --entrypoint tar evolution \
  -czf /backup/evolution-store.tar.gz -C /evolution/store .

sudo chown "$(id -u):$(id -g)" "$BACKUP"/*.gz
install -m 600 deploy/.env "$BACKUP/deploy.env"
chmod 600 "$BACKUP"/*.gz "$BACKUP"/deploy.env
ls -l "$BACKUP"
```

If you do not use the `whatsapp` profile, stop only `harness` and skip the `pg_dump` and Evolution lines. You
should see the containers stop, the `tar` helper containers created and removed, and a listing with the files
above, all mode `0600` in a `0700` folder. Check the archives without extracting secrets:

```bash
tar -tzf "$BACKUP/poph-data.tar.gz" | sort
tar -tzf "$BACKUP/evolution-instances.tar.gz" | sort
gzip -t "$BACKUP/evolution-postgres.sql.gz" && echo "pg_dump gzip OK"
```

The Harness archive lists `harness.db`, `rag.db`, `managed.json`, `secrets/cipher.key`, `blobs/` when there are
attachments, `avatars/` when pictures were cached, `backups/` after a migration and `first-admin-token` only if
you did not remove it. The instances archive lists one folder per instance id; the store archive can be nearly
empty. Start again with `docker compose -f deploy/compose.yaml up -d` and check `/healthz`.

## Back up a Linux package installation

With the service stopped:

```bash
umask 077
BACKUP="$HOME/poph-backup-$(date +%Y%m%d-%H%M%S)"
install -d -m 700 "$BACKUP"
sudo systemctl stop poph
sudo tar -czpf "$BACKUP/poph-data.tar.gz" -C /var/lib/poph data
if sudo test -f /etc/poph/poph.env; then sudo install -m 600 /etc/poph/poph.env "$BACKUP/poph.env"; fi
if sudo test -f /var/lib/poph/poph.toml; then sudo cp -a /var/lib/poph/poph.toml "$BACKUP/poph.toml"; fi
sudo chown "$(id -u):$(id -g)" "$BACKUP"/*
chmod 600 "$BACKUP"/*
ls -l "$BACKUP"
sudo systemctl start poph
```

You should see `poph-data.tar.gz` (and `poph.env` or `poph.toml` when present) mode `0600` in a `0700` folder,
then the service starting again. If you changed `data.directory` in `poph.toml`, archive that folder instead. The
data archive includes the databases, `secrets/cipher.key`, `managed.json`, attachments and the installed search
model under `models/`.

## Restore a Docker installation

Restore into a clean stack, or after stopping the current stack and replacing its volumes. If you are testing a
backup, use another project (`-p`) so the running installation stays untouched. Set a free `POPH_PORT` and a
separate `POPH_NETWORK` for that project (otherwise `up -d` collides on port 7480 or reuses the network of the
running stack), and keep `-p` on every `docker compose` command. Keep `deploy/.env` from the
backup so `EVOLUTION_API_KEY` and `POSTGRES_PASSWORD` match the restored PostgreSQL and Evolution data.

```bash
umask 077
RESTORE_PROJECT=poph-restore
export POPH_PORT=7481
export POPH_NETWORK="$RESTORE_PROJECT"
install -m 600 "$BACKUP/deploy.env" deploy/.env
docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml create

docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml run --rm --no-deps --user 0:0 \
  -v "$BACKUP:/backup:ro" --entrypoint sh harness \
  -c 'find /var/lib/poph -mindepth 1 -delete && tar -xzf /backup/poph-data.tar.gz -C /var/lib/poph'

docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml run --rm --no-deps --user 0:0 \
  -v "$BACKUP:/backup:ro" --entrypoint sh evolution \
  -c 'find /evolution/instances -mindepth 1 -delete && tar -xzf /backup/evolution-instances.tar.gz -C /evolution/instances'

docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml run --rm --no-deps --user 0:0 \
  -v "$BACKUP:/backup:ro" --entrypoint sh evolution \
  -c 'find /evolution/store -mindepth 1 -delete && tar -xzf /backup/evolution-store.tar.gz -C /evolution/store'

docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml up -d postgres
docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml ps postgres
gzip -dc "$BACKUP/evolution-postgres.sql.gz" \
  | docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml exec -T postgres psql -v ON_ERROR_STOP=1 -q -U evolution -d evolution

docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml up -d
docker compose -p "$RESTORE_PROJECT" -f deploy/compose.yaml ps
```

`create` creates the containers and volumes without starting them; the `run` commands replace the data in the
`poph-data` and Evolution volumes with the archives. Wait until `ps postgres` shows `healthy`, then load the dump
into the fresh `evolution` database; `psql` exits with code 0. After `up -d`, `ps` should show `harness`,
`evolution` and `postgres` running, with only the Harness port published on `127.0.0.1` (at `POPH_PORT`, 7481 in
the block). Skip the `evolution` and
PostgreSQL commands if the backup has no `whatsapp` profile. To restore over an existing installation, stop the
stack first (`docker compose -f deploy/compose.yaml down` keeps the volumes), restore the volume contents as above
and replace the PostgreSQL volume with a fresh one because the dump creates its tables. Never run `down -v` unless
you intend to delete the volumes; keep `deploy/.env` and the backup until the restored data is confirmed. If you
prefer the original port 7480, stop the running stack before `up -d`; still keep `-p` for the separate restore
project.

## Restore a Linux package installation

With the service stopped, move the current data folder aside (do not delete it), restore the archive and start
the service. The `tar` archive keeps the file modes; `chown` gives the files to `poph` on the target host, where
the system user id can differ from the machine that made the backup.

```bash
sudo systemctl stop poph
sudo mv /var/lib/poph/data "/var/lib/poph/data.before-restore-$(date +%Y%m%d-%H%M%S)"
sudo tar -xzpf "$BACKUP/poph-data.tar.gz" -C /var/lib/poph
sudo chown -R poph:poph /var/lib/poph/data
if [ -f "$BACKUP/poph.env" ]; then sudo install -m 600 -o poph -g poph "$BACKUP/poph.env" /etc/poph/poph.env; fi
if [ -f "$BACKUP/poph.toml" ]; then sudo install -m 600 -o poph -g poph "$BACKUP/poph.toml" /var/lib/poph/poph.toml; fi
sudo systemctl start poph
sudo systemctl status poph --no-pager
```

You should see the service `active (running)` and `journalctl -u poph` showing `server is up`. If the restore
fails, stop the service, move the restored folder aside and move the `data.before-restore-*` folder back.

## What to check after restoring

1. `curl -fsS http://127.0.0.1:7480/healthz` returns `status: ok` and the expected schema version.
2. Sign in to the Console with the administrator token you stored earlier (or with the `first-admin-token` if it was in the backup; read it and remove it as in [First access](../../getting-started/server.md#first-access)).
3. The organization, assistant, instructions, knowledge snippets and product catalogue are present.
4. Opening the assistant's **Test** tab shows the previous test conversations and their messages.
5. With the `whatsapp` profile, **WhatsApp and channels** shows the instance and its state, and Evolution can list the instance. Do not paste the full Evolution instance response: it contains instance tokens.
6. `poph doctor` reports no error (warnings such as `transcription: off` are expected), and a stored integration secret still works, which proves the restored cipher key is the right one.

## Security of the backups

A backup from this runbook contains `secrets/cipher.key`, `managed.json`, `deploy/.env` or `poph.env` (provider
key and Evolution/PostgreSQL passwords), the PostgreSQL dump (instance tokens, messages, contacts) and the
Evolution authentication folder. Treat every backup as customer data and secret material:

- create the folder with mode `0700` and files with mode `0600` (the commands set `umask 077`);
- keep the backup off the server, encrypted at rest (vault, encrypted disk or restricted private bucket) and access-controlled;
- never commit it, attach it to an issue, or send it through chat; if a copy leaks, rotate the provider key, `EVOLUTION_API_KEY`, `POSTGRES_PASSWORD` and the administrator tokens;
- keep the cipher key with the backup: without it stored secrets cannot be decrypted, and managed mode will not create a replacement key for an existing database;
- test a restore periodically and remove old copies you no longer need.

The org backup in [Back up and restore an org](backup-and-restore.md) is different: the file is created by the
API or `poph backup export` and is not a substitute for this whole-server copy.

## Limitations

- Verified on 2026-12-25 at commit `9a1ba165` with the Docker stack (Harness, Evolution API 2.3.8 and PostgreSQL
  17.12 in a throwaway project, restored into a fresh project) and with the x64 package data folder. The token,
  cipher key, organization, assistant, knowledge snippet and test-chat messages survived; the Evolution instance
  was listed after the restore.
- No real WhatsApp number was paired (the instance was created but the QR was not scanned), so restoring a
  connected WhatsApp session was not exercised; the Evolution files and dump are included for that purpose.
- PostgreSQL was restored into a fresh database; loading the dump into a database that already has tables is not
  supported by these commands. A copy made while the Harness or Evolution is running is not consistent.
- `backup-and-restore.md` (organization-level export/import) was not changed by this page.
