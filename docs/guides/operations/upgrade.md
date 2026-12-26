# Upgrade the version

**When to use:** moving an installed server (Docker Compose or the Linux systemd package) to a newer release.

**Before you start:** read the release notes and take a full backup with
[Back up and restore the whole server](server-backup.md). The managed mode also makes its own database backup
before migrating, but only when the schema changes; the full backup is what lets you return to the previous
version safely.

## How managed mode protects the upgrade

`poph serve --managed` is the startup path used by the container image and the systemd unit. When it opens a
database whose schema is older than the binary supports, it:

1. copies each existing database coherently with SQLite `VACUUM INTO` into
   `<data>/backups/<schema-version>-<UTC-timestamp>/` (`harness.db`, and `rag.db` when present; folder `0700`,
   files `0600`);
2. verifies the copy against the source schema version and aborts startup without migrating if the copy fails;
3. runs the migrations and logs `database backup created before migration` and `databases migrated`;
4. keeps the three newest backup folders and prunes older ones only after a successful migration.

If the schema changes, startup migrates and creates the `backups/` folder described above. If the schema is the
same on both versions (for example 0.1.0 to 0.5.0, both schema 45), startup migrates nothing, logs no migration
line and does not create `backups/`; the full backup from [Back up and restore the whole server](server-backup.md)
is still the backup to take before updating.

If the database is newer than the binary, startup fails and explains it before changing anything. Migrations
only move forward and a published migration is never edited; there is no command to undo a migration, so the
way back from a migrated database is restoring the copy.

## Upgrade a Docker installation

1. **Back up** the installation as described in
   [Back up and restore a Docker installation](server-backup.md#back-up-a-docker-installation).

2. **Pin the new image and recreate the Harness.** Edit `deploy/.env` and set the new tag, for example
   `POPH_IMAGE=ghcr.io/vallewillian-source/pop-harness:0.5.0` (the default `:latest` also moves, but a pinned
   tag makes a rollback exact). From the repository folder:

   ```bash
   docker compose -f deploy/compose.yaml pull harness
   docker compose -f deploy/compose.yaml up -d
   docker compose -f deploy/compose.yaml ps
   curl -fsS http://127.0.0.1:7480/healthz
   ```

   You should see the new image pulled, `harness` recreated (`Recreate` / `Recreated`), the same named volumes
   kept, `ps` showing `Up ... (healthy)` and the health response with `"status":"ok"` and the new version. Only
   the Harness is recreated; Evolution and PostgreSQL keep running.

3. **Check the migration and logs.** If the schema changed, `docker compose -f deploy/compose.yaml logs harness`
   shows `database backup created before migration path=/var/lib/poph/backups/<old-schema>-<timestamp>` and
   `databases migrated`. Confirm the backup and the new schema:

   ```bash
   docker compose -f deploy/compose.yaml run --rm --no-deps --user 0:0 --entrypoint sh harness \
     -c 'ls -l /var/lib/poph/backups; ls -l /var/lib/poph/backups/*'
   ```

   You should see up to three folders named with the previous schema version and a UTC timestamp, each with
   `harness.db` (mode `0600`). If `databases.harness` is the same before and after the update, the schema did not
   change: there is no `backups/` folder and no migration line, and that is expected. The health response shows
   `databases.harness` equal to the new schema (45 in this release). Verify that you can sign in to the Console
   with your stored token and that organizations, assistants, knowledge and test-chat history are there. With
   the `whatsapp` profile, check the instance and pairing state in **WhatsApp and channels**.

4. **Roll back.** If the schema did not change, set the previous `POPH_IMAGE` tag in `deploy/.env` and run
   `docker compose -f deploy/compose.yaml up -d`; the data stays. If the migration ran, the old binary may not
   open the newer schema, so restore the full backup from [Back up and restore the whole server](server-backup.md)
   with the previous image tag (or restore the database copies under `/var/lib/poph/backups/` and the previous
   image; keep the current files until the old version answers `/healthz`). Do not delete the backup until you
   have confirmed the new version.

## Upgrade a Linux package installation

Run the commands below in the same shell session, or replace `${OLD_VERSION}` in step 4 with the previous
version number.

1. **Back up and keep the previous binaries.** Take the backup from
   [Back up and restore a Linux package installation](server-backup.md#back-up-a-linux-package-installation),
   and keep a copy of the current executables so a rollback does not need the old package:

   ```bash
   OLD_VERSION=$(/opt/poph/bin/poph --version | awk '{print $2}')
   sudo install -m 0755 /opt/poph/bin/poph "/opt/poph/bin/poph.${OLD_VERSION}"
   sudo install -m 0755 /opt/poph/bin/poph-extractor "/opt/poph/bin/poph-extractor.${OLD_VERSION}"
   ```

2. **Download and verify the new package** from the Releases page, following
   [Download and verify the release files](../../getting-started/server.md#1-download-and-verify-the-release-files).
   The package names are `pop-harness-server-<version>-linux-x64.tar.gz` and `...-linux-arm64.tar.gz`.

3. **Stop the service, replace the binaries and the unit, and start it:**

   ```bash
   sudo systemctl stop poph
   sudo systemctl status poph --no-pager
   tar -xzf pop-harness-server-0.5.0-linux-x64.tar.gz
   cd pop-harness-server-0.5.0-linux-x64
   sha256sum -c SHA256SUMS
   sudo install -m 0755 poph poph-extractor /opt/poph/bin/
   sudo install -m 0644 poph.service /etc/systemd/system/poph.service
   sudo systemctl daemon-reload
   sudo systemctl start poph
   sudo systemctl status poph --no-pager
   curl -fsS http://127.0.0.1:7480/healthz
   ```

   `status` should show `active (running)` and the health response `"status":"ok"` with the new version. If the
   schema changed, `journalctl -u poph -n 50 --no-pager` shows `database backup created before migration
   path=data/backups/<old-schema>-<timestamp>` and `databases migrated`. The backups are in
   `/var/lib/poph/data/backups/`, each with `harness.db` and `rag.db` mode `0600`. If `databases.harness` is the
   same before and after the update, the schema did not change: there is no `backups/` folder and no migration
   line, and that is expected. Sign in with the stored token and verify the organizations, assistants and
   test-chat history.

4. **Roll back.** Stop the service, put the previous binaries back and restore the pre-upgrade data folder:

   ```bash
   sudo systemctl stop poph
   sudo install -m 0755 "/opt/poph/bin/poph.${OLD_VERSION}" /opt/poph/bin/poph
   sudo install -m 0755 "/opt/poph/bin/poph-extractor.${OLD_VERSION}" /opt/poph/bin/poph-extractor
   sudo mv /var/lib/poph/data "/var/lib/poph/data.after-upgrade-$(date +%Y%m%d-%H%M%S)"
   sudo tar -xzpf "$BACKUP/poph-data.tar.gz" -C /var/lib/poph
   sudo chown -R poph:poph /var/lib/poph/data
   sudo systemctl start poph
   sudo systemctl status poph --no-pager
   ```

   If the schema did not change, restoring the data folder is optional; with a migrated database it is the safe
   way back, because the previous binary cannot open a newer schema. The commands are the same as
   [Restore a Linux package installation](server-backup.md#restore-a-linux-package-installation). Keep the
   moved folder until the old version answers `/healthz`, then delete it.

## If the upgrade does not start

- Check the log first (`docker compose -f deploy/compose.yaml logs harness` or `journalctl -u poph`). A failure
  before migration (backup copy failed, missing cipher key, database newer than the binary) changes no
  database; fix the cause and start again.
- A failure after migration: stop the new version and use the rollback above with the previous binary and the
  backup. Migrations only move forward.
- Do not run `poph migrate` while the server is running, do not delete the data folder to "reset" an
  installation, and do not skip the backup. The server also migrates when it opens the database; the managed
  path takes the coherent backup first.

## Source checkout (development)

For a local checkout built with Cargo, the same safe order applies: stop the server, keep the current binary
and a copy of the data folder with the server stopped, update the code, build with `cargo build -p poph`, run
`poph --config <file> migrate` with the server stopped, check `poph --config <file> doctor`, then start again
and check `/healthz`. To go back, stop the new version, put the previous binary back and restore the data folder
copy; a database already migrated by the new version may not open with the old binary, so the copy is the safe
way back.
