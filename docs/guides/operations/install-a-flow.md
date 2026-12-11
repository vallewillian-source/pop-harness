# Runbook 7 — Install a flow

When to use it: the organisation already has a flow written (`.flow`) and you want to put it in force for an agent to
start services through it. Publishing creates a **numbered, immutable revision**; the draft may keep being edited
without touching whoever is already being served by the published revision.

What has to be ready: a migrated installation, an org and an agent created, and the flow file at hand. None of that
needs the server up.

**Verification of this page:** 23/11/2026, with the `cargo build -p poph` binary at commit `6ececcf`, in a throwaway
folder at `/tmp/fx31/runbook2`, without LLM and without WhatsApp. The data is fictional (org `clinica-norte`, agent
`attendant`, flow `agendar_visita`).

## Step by step

```bash
BIN=target/debug/poph
export POPH_DATA_DIRECTORY=/tmp/fx31/runbook2/data   # proof only; in production it is the real data folder

# 1. Validate before publishing: exits with 0 when it compiles and 1 when there is an error.
$BIN flow validate agendar.flow

# 2. Publish. The first time, it creates the flow and publishes revision 1.
$BIN --org clinica-norte flow publish agendar.flow

# 3. Check that it is there and which revision is in force.
$BIN --org clinica-norte flow list
$BIN --org clinica-norte flow show agendar_visita

# 4. Release the flow to the agent — the agent only uses a flow released to it.
$BIN --org clinica-norte flow release --flow agendar_visita atendente

# 5. Check the Cases that already exist (none, in a clean installation).
$BIN --org clinica-norte case list
```

Output observed in the proof (trimmed):

```
$ poph flow validate agendar.flow
agendar.flow: valid script.

$ poph --org clinica-norte flow publish agendar.flow
flow `agendar_visita` created and published as revision 1.

$ poph --org clinica-norte flow list
01a209c9-d1af-7223-b927-a08c8ab58a04  active    agendar_visita   Book visit  (revision 1, version 2)

$ poph --org clinica-norte flow release --flow agendar_visita atendente
flow `agendar_visita` released to agent `Attendant`.
```

## Publishing a new revision

The flow already exists, so the publication requires the current version (the `--if-match`), which comes from `flow
show`:

```bash
$BIN --org clinica-norte flow show agendar_visita --json   # see `version`
$BIN --org clinica-norte flow publish agendar-v2.flow --if-match 2
$BIN --org clinica-norte flow diff agendar_visita --from 1 --to 2
```

- Without `--if-match`, the CLI refuses and explains: *the flow already exists: inform --if-match with the current version*.
- An old version answers a conflict (*the version informed does not match*) and **nothing is written**. It is the same
  protection against two people publishing at the same time.
- Revision 1 stays identical after 2: what changes is the revision the flow starts using.
- The `diff` shows what changed and **how many services are stuck in each revision**, so that you do not publish
  without knowing who stays where.

## Formatting the script

```bash
$BIN flow format agendar.flow             # shows the canonical form on screen
$BIN flow format agendar.flow --write  # writes to the file itself
```

Formatting is idempotent: formatting the output again changes nothing. A script that does not compile exits with 1 and
the file is not touched.

## What to check afterwards

- `flow list` shows the flow with the right revision.
- `flow show <slug>` shows the draft and the revision in force today.
- `agent show <agent>` lists the flows released to it.
- `case list` starts bringing Cases when the agent starts a service through that flow.

## If it fails

| Message | Cause | What to do |
|---|---|---|
| `the script does not pass the validation: N error(s)` | the script does not compile | `flow validate` shows line and column; nothing was written |
| `inform --if-match with the current version` | the flow already exists | `flow show` and repeat with the version |
| `the version informed does not match` | another publication entered before | read again and repeat; your attempt wrote nothing |
| `there is no flow ... in this org` | wrong slug/id or from another org | `flow list` |
| `agent ... not found` | wrong agent slug | `agent list` |

## What not to do

- Do not edit the database by hand to "fix" a revision: a published revision is immutable by trigger, and the `UPDATE`
  attempt fails. The path is to publish another revision.
- Do not use the `--if-match` of an old read after someone else has published.
- Do not release the flow to the agent before checking that the published revision is the one you want.

## Runbook 8 — When a flow does not start

Check in this order. Each step is a command or a field in the turn record; none needs the server stopped.

1. **Is the engine on?** `poph doctor` shows whether the flow engine runs. With `[flows] active = false`, the G9 gate,
   the flow block in the prompt, the flow tools and the effects are all off. Conversations and Cases keep working.
2. **Is the flow published and granted to this agent?** `poph --org <org> flow show <slug>` shows the revision in
   use. `poph --org <org> agent show <agent>` lists the flows granted to the agent. A flow that is not granted is
   never offered to the Jev, so it never starts.
3. **Is the Case open and without an active execution?** `poph --org <org> case list --agent <agent>` shows the
   Cases and their executions. A closed Case does not start a flow; the customer's next message opens a new Case. An
   active execution blocks a new one: finish it or abandon it (`POST .../flow-runs/{run_id}/abandon`).
4. **What did the Jev decide?** The `turns.jev_json` record of the turn has the G9 result (`gate: "g9"`, `reason`,
   `confidence`, `margin`). `none`, low confidence or a narrow margin means nothing starts, by design. `fallback`
   means the Jev failed and the model received the `fluxo_iniciar` tool. Two flows with similar triggers can tie: make
   the `when` and `not_when` texts of each flow more distinct.
5. **Is the agent within the limit?** The G9 does not ask when the agent has more than 20 flows granted; the API
   refuses the 21st.
6. **Metrics.** `poph_flows_g9_none_total`, `poph_flows_g9_below_threshold_total` and
   `poph_flows_g9_fallback_total` are incremented by the turn. `poph_flows_executions_started_total`,
   `poph_flows_executions_completed_total`, `poph_flows_executions_abandoned_total`,
   `poph_flows_executions_failures_total` and `poph_flows_rule_errors_total` are incremented by the store, in the
   instance that runs `poph serve` (`docs/concepts/flows-and-cases.md` §5.4).
