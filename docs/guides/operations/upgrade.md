# Runbook 2 — Upgrade the version

**When to use:** replacing the binary with a new version of the code.

**Prerequisites:** access to the data folder and to the current binary; the server must be stopped.

## Safe order

1. **Stop the server** (see [Runbook 1](start-and-stop.md)).
2. **Keep the current binary and a copy of the data folder**, with the server stopped:

   ```bash
   cd pop-harness
   cp target/debug/poph /tmp/poph-version-anterior
   cp -a /tmp/hr58b-run/a/data /tmp/hr58b-run/a/data.before-da-atualizacao
   ```

   Replace `/tmp/hr58b-run/a/data` with the real data folder of the installation.

3. **Bring in the new version of the code** through the team's git workflow.
4. **Compile:**

   ```bash
   cd pop-harness
   cargo build -p poph
   ```

   In the verification, with the cache already in place, it took about 10 s and rebuilt `poph-server` and `poph`.
   From scratch it takes longer.

5. **Migrate the databases** (server stopped):

   ```bash
   ./target/debug/poph --config /tmp/hr58b-run/a/poph.toml migrate
   ```

   Running it again does nothing. In the verification, the harness database went from version 0 to 2 the first
   time, and the second run answered `was already at version 2`. Exit code `0` = databases up to date.

6. **Check:** `./target/debug/poph --config /tmp/hr58b-run/a/poph.toml doctor` with no errors.
7. **Start** again ([Runbook 1](start-and-stop.md)) and check `/healthz`.

## If the start fails

1. Stop the new version (Ctrl-C or SIGINT).
2. Put the binary back: `cp /tmp/poph-version-previous target/debug/poph`.
3. If the migration already ran, restore the data folder. With the server stopped, move the current one aside and
   restore the copy (do not delete anything):

   ```bash
   mv /tmp/hr58b-run/a/data /tmp/hr58b-run/a/data.after-da-failure
   mv /tmp/hr58b-run/a/data.before-da-atualizacao /tmp/hr58b-run/a/data
   ```

4. Start the previous version and check `/healthz`.

**Not verified:** whether the old binary opens a database that the new version has already migrated. I did not test
it. That is why the safe way back is the copy from step 2. Migrations only move forward (`docs/reference/data.md`: a published
migration is not edited), and there is no command to undo a migration.

## What not to do

- Do not migrate with the server running.
- Do not trust a copy of the data folder made while the server was running: it may be half-written.
- Do not skip the copy: the way back depends on it, and writes made after the copy are lost when you go back.
