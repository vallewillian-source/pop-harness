# Runbook 11 — Automatic close of inactive conversations

**When to use:** before turning on the automatic close of conversations whose customer went silent, when
tuning its timing, and whenever you need to see what it would close, audit what it closed, or turn it off.

The routine closes a conversation when the customer's last message is older than `inactivity_minutes`, the
customer is not waiting for a first reply, no attendant message or assignment is recent, and no turn or
outbound delivery is in progress. The full eligibility rule is in
[`docs/reference/data.md`](../../reference/data.md) ("Automatic close by customer inactivity"), and every key,
default and valid range is in [`docs/reference/configuration.md`](../../reference/configuration.md)
("Automatic close (`[auto_close]`)"). This runbook does not repeat either list; it covers operating it.

**Prerequisites:**

- compiled binary (`cargo build -p poph`);
- `poph.toml` written, with the databases already migrated (`poph migrate` once on a new data folder);
- for the live routine, a binary whose `serve` runs the periodic automatic close. The read-only preview
  below works on any binary that has this runbook.

**Verification of this page:** the preview commands were exercised by the automated CLI tests
(`cargo nextest run --locked -p poph -E 'test(auto_close)'`) on the commit that adds this page: the preview
lists the same conversations as the store selection, leaves `PRAGMA data_version` and the
`conversations`, `audit_log` and `org_events` rows unchanged, and refuses an unknown `--org`. The systemd,
container and host restart steps were **not** run against a live deployment in that verification; they are
the ordinary restart of your installation with new environment, plus the checks listed under
"What to check afterwards".

## First look: the preview (read-only)

The preview answers "what would close **now**, with the effective configuration?" and writes nothing to any
database. It is safe to run while the server is up: it only reads. An unknown org exits with status 1 and
names the missing slug or id on stderr.

```bash
./target/debug/poph --config /path/to/poph.toml auto-close preview
./target/debug/poph --config /path/to/poph.toml --org <id-or-slug> auto-close preview
./target/debug/poph --config /path/to/poph.toml auto-close preview --json
```

The text output starts with the effective configuration (`enabled`, `interval_minutes`,
`inactivity_minutes`, `max_per_cycle`, `channels`, after the file and the environment are merged), then,
per org, the count and one line per conversation: id, channel, status and how many minutes ago the
customer wrote last. The cycle closes at most `max_per_cycle` conversations across all orgs, oldest
customer message first; when the preview hits that bound it says so, and the rest would close on the next
cycles. The JSON form has the same content plus `report_version: 1`, a `cutoff_ms` timestamp and a
`capped` flag.

Before the first enable on a real installation, run the preview against a **copy** of the databases
(server stopped while copying, or a restored backup): point `--config` (or `POPH_DATA_DIRECTORY`) at the
copy's folder. The preview on the live database is also read-only, but the copy keeps the count honest
while the server keeps writing.

## Turning it on, tuning it, and turning it off

The routine is disabled by default (`enabled = false`) and runs inside the `poph serve` process: there is
no external cron and no separate service to schedule. Configuration precedence is defaults, then
`poph.toml`, then the environment (`POPH_AUTO_CLOSE_ENABLED`, `POPH_AUTO_CLOSE_INTERVAL_MINUTES`,
`POPH_AUTO_CLOSE_INACTIVITY_MINUTES`, `POPH_AUTO_CLOSE_MAX_PER_CYCLE`; `channels` is TOML-only). An
invalid value refuses the boot naming the field (`auto_close.interval_minutes` and so on), so a typo fails
loudly instead of being ignored.

In `poph.toml`:

```toml
[auto_close]
enabled = true
interval_minutes = 20
inactivity_minutes = 60
max_per_cycle = 500
channels = ["whatsapp"]
```

Or only in the environment of the `poph serve` process:

```bash
export POPH_AUTO_CLOSE_ENABLED=true
export POPH_AUTO_CLOSE_INTERVAL_MINUTES=20
export POPH_AUTO_CLOSE_INACTIVITY_MINUTES=60
export POPH_AUTO_CLOSE_MAX_PER_CYCLE=500
```

Changing the effective values needs a process restart (the configuration is read at boot). Where the
variables go depends on how the process is supervised; the routine itself is identical in all three:

- **systemd (user unit):** put the variables in the unit's `Environment=` lines or in the
  `EnvironmentFile=` the unit already loads, then restart and follow the journal:

  ```bash
  systemctl --user restart <unit>
  journalctl --user -u <unit> -f
  ```

- **Container:** pass the variables to the container (`-e POPH_AUTO_CLOSE_ENABLED=true`, or the
  `environment:` section of the compose file when one exists) and recreate or restart the container; the
  logs are read with the container tool (`docker logs -f <container>`). There is no separate timer or
  sidecar to deploy.
- **Host (no unit, started by hand or by a script):** export the variables in the same environment that
  launches `poph serve`, or set them in `poph.toml`, and restart the process. If the output is redirected
  to a file (see [Runbook 1](start-and-stop.md)), follow that file.

To turn it off, set `enabled = false` (`POPH_AUTO_CLOSE_ENABLED=false` in the environment, or in
`poph.toml`) and restart the process. That is the whole rollback for future cycles; see "Rollback" below
for what it does not undo.

Tuning guidance:

- raise `inactivity_minutes` when the preview lists conversations an attendant would still answer;
- lower `max_per_cycle` to drain a large backlog slowly (oldest customer message first);
- `interval_minutes` only controls how often cycles run; the first cycle runs one full interval after
  boot, so a restart never closes anything in its first minutes.

The channels `internal`, `assistant`, `test` and `site` are always excluded, even if `channels` lists
them; putting one of them in `channels` is a configuration error that refuses the boot. The routine sends
no message to the customer when it closes: no outbound delivery is created.

## Following the routine: logs and metrics

Logs go to the server's standard output and error, under the `poph_server::auto_close` target:

- at boot, one line with the effective state: the enabled configuration (interval, inactivity, channels)
  or that the automatic close is disabled;
- per cycle that closed something (or failed), one `info` line with `closed`, `candidates`, `orgs`,
  `duration_ms` and `capped`; empty cycles stay in `debug`;
- a failure in one org is a `warn` line with the org and the error code, and the cycle continues with the
  next org; a crashed cycle is logged as an error and the loop continues.

Empty cycles are quiet on purpose: absence of a line is not a failure. To follow a systemd unit:

```bash
journalctl --user -u <unit> -f | grep auto_close
```

Metrics are on the server's `/metrics` endpoint:

```bash
curl -s http://127.0.0.1:<port>/metrics | grep poph_auto_close_
```

- `poph_auto_close_conversations_total`: conversations closed by the routine, cumulative;
- `poph_auto_close_cycles_total`: cycles run, cumulative;
- `poph_auto_close_cycle_failures_total`: failed cycles, cumulative;
- `poph_auto_close_last_cycle_duration_seconds`: duration of the last cycle, in seconds.

If these names are absent, the running binary does not have the periodic routine yet (the preview still
works); build and install a binary that does before enabling anything.

## Auditing what was closed

Every automatic close writes the same rows inside one transaction as a manual close: the conversation
status, its Case, one `audit_log` row and one `conversation.updated` event. To audit, query those rows
(read-only; a SQLite reader such as `sqlite3 -readonly` against a copy, or the running database in
read-only mode):

```sql
SELECT org_id, entity_id, detail_json, created_at
  FROM audit_log
 WHERE actor_kind = 'system' AND actor_id = 'auto_close' AND action = 'close'
 ORDER BY created_at DESC;
```

`detail_json` carries `{"reason":"inactivity","inactivity_minutes":N,"last_customer_message_at":T}`
with `T` in milliseconds since the Unix epoch. The Cases closed by the routine match by source and
reason text:

```sql
SELECT org_id, conversation_id, closed_at, closed_reason
  FROM cases
 WHERE closed_by = 'system'
   AND closed_reason = 'closed automatically after customer inactivity';
```

## What to check afterwards

- the boot log line shows the configuration you intended (or that the automatic close is disabled);
- `poph_auto_close_cycles_total` grows by one per interval and
  `poph_auto_close_conversations_total` matches the audit query count above;
- the Console lists the closed conversations as closed without a page reload (the close publishes
  `conversation.updated`, and the counters drop because they already exclude closed conversations);
- no new outbound delivery appears for a closed conversation: the routine creates none.

## Rollback

- **Stop future closes:** set `enabled = false` in the environment of the `poph serve` process (or in
  `poph.toml`) and restart the process. No rebuild is needed, and there is no migration to undo.
- **Previous binary:** without a migration, the previous binary opens the same databases. Keep the old
  binary and the database backups from the installation step, as in
  [Runbook 2 — Upgrade](upgrade.md).
- **Undo a close:** there is none in place. Undoing an unwanted close means restoring a database backup
  taken before it, as in [Runbook 3 — Backup and restore](backup-and-restore.md). That is why the routine
  ships disabled and why the preview exists: look before turning it on. A customer message after the close
  reopens the conversation (next section), but that is the customer's return, not an undo.

## Closed reopens on the next message

A conversation closed by the routine is not terminal. When the customer writes again on WhatsApp, the intake
reopens the same conversation (and its Case) instead of starting a new one, and the agent answers there; the
fresh customer message also keeps the following cycles from closing it again right away. The same reopening
applies to a manual close. See [`input-and-output.md` §9](../../concepts/input-and-output.md).

Nothing else changes: in particular, reopening a `transferred` conversation back to `open` does not restart
the inactivity clock — only recent human activity does (see the eligibility rule in
[`docs/reference/data.md`](../../reference/data.md)).

**Rollback.** There is no migration and no flag: roll back by reinstalling the previous binary (above).
Conversations already reopened stay open and can be closed by hand; the database needs no conversion in
either direction.

## What not to do

- Do not enable the routine without running the preview first, ideally on a copy of the databases.
- Do not edit the database to move a conversation out of `closed`, and do not delete its Case or audit
  rows: the state is written atomically (status, Case, audit, event), and hand edits break that
  agreement.
- Do not add `internal`, `assistant`, `test` or `site` to `channels` expecting them to close: the boot
  refuses them, and the selection excludes them regardless.
- Do not schedule the close with an external cron or timer instead of the in-process routine: the
  eligibility re-check inside the write transaction is part of the safety of the close.
