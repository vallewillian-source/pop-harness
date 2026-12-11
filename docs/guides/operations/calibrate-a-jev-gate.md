# Runbook 5 — Calibrate a Jev gate

**When to use:** deciding whether a gate is on by default or only on one agent, or measuring the effect of a change
before touching the default.

**What Jev is:** the service that decides, by choosing among known options, things like handing off to a human, waiting
longer or processing now. It is separate from the text model. The full details are in `docs/concepts/jev.md`.

## The gates

| Gate | Question it answers | On by default |
|---|---|---|
| G1 | hand off to a human now? | no |
| G3 | needs knowledge base, product or nothing? | **yes** |
| G4 | which department receives the handoff? | no |
| G5 | which product does the customer want? | **yes** |
| G6 | can the reply be sent? | no |
| G7 | is it prompt injection or abuse? | no |
| G8 | did the customer end the conversation? | **yes** |

The default is in code, in the `default()` function in `crates/poph-types/src/config.rs`: G3, G5 and G8 on, the others
off (confirmed by reading the code). Changing the default is a code change and goes through review; it is not just a
configuration edit.

The global switch is `[jev] active`, which comes off (`docs/reference/configuration.md`: "turns Jev on"). The variable
`POPH_JEV_ACTIVE` overrides the file. With the global switch off, Jev is not consulted, even with the gates on. This
effect was not tested in this run; the reading comes from the documentation.

## Turn on and off

**For the whole installation** (`poph.toml`):

```toml
[jev]
active = true
url_base = "https://api.typesafe.ai"

[jev.gates]
g1 = true
```

With Jev on, set `TYPESAFE_API_KEY` in the environment. **Not verified** with the real Jev: the verification did not
have the key.

**On one agent only** (it is the only per-agent setting):

```bash
cd pop-harness
./target/debug/poph --config /tmp/hr58b-run/a/poph.toml --org clinica-prova agent show atendente-prova --json
./target/debug/poph --config /tmp/hr58b-run/a/poph.toml --org clinica-prova agent update atendente-prova \
  --if-match 1 --offline --jev-json '{"active": true, "gates": {"g1": true, "g4": false}}'
```

- `--if-match` is the version read in `agent show` (the `version` field). If it does not match, the change is refused
  with `version conflict ... expected 2, current 1` (confirmed).
- `{"active": false}` turns off all gates for that agent. Whatever the agent does not declare inherits from the global setting.
- Returning to `{}` inherits everything from the global setting. **Not tested** going back.

**There is no per-org setting.** What you switch is the whole installation or each agent. To change a whole org, adjust
each of its agents.

## Measure before changing the default

The labeled sets are in `tests/jev/g1.jsonl` through `tests/jev/g8.jsonl`. With the real Jev:

```bash
cd pop-harness
TYPESAFE_API_KEY='<key do Jev>' ./target/debug/poph --config /tmp/hr58b-run/a/poph.toml jev eval g1 tests/jev/g1.jsonl
TYPESAFE_API_KEY='<key do Jev>' ./target/debug/poph --config /tmp/hr58b-run/a/poph.toml jev eval g1 tests/jev/g1.jsonl --json > /tmp/g1-real.json
```

(`<key do Jev>` = the Jev key, to be replaced with the value stored outside the repository.)

- Read the hits, abstentions and errors. The most important is the **confident wrong decision** (`docs/concepts/jev.md`
  explains how to read it and gives the measurements of 2026-11-20 for each gate).
- When changing the default, measure with the real Jev first.

**Beware of the fake Jev.** `scripts/fake-jev.py` is only for testing the plumbing, not the quality.
In the verification, I ran `jev eval g1` against it: 135 cases, 113 hits and 22 errors, 0 call failures. These numbers
**do not** support any decision. With `g5`, the fake answered no questions (it only covers some gates), and the output
showed abstention in every case. That is a limit of the fake, not of the command.

**Not verified in this run:** measurement with the real Jev (no key) and the effect of the gate inside a turn (requires
the LLM provider).

## What not to do

- Do not turn on a gate by default without measuring with the real Jev.
- Do not use the fake Jev to make decisions.
- Do not expect per-org settings: it is per installation or per agent.
