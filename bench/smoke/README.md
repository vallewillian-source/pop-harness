# Benchmark smoke

The smoke runs three cases of `bench/cases/cases.jsonl` on the three harness
adapters, one conversation per case and harness, and writes one
`result.json` that shows what the records prove: the same model, the same
temperature, the same base URL, the same six tools and comparable per-turn
clocks, tokens and turn counts.

It is a smoke, not a measurement round. The conversations are written under the
output directory and are **excluded from the final benchmark dataset**;
`result.json` says so in `in_final_dataset`.

## What it checks

The three cases come from `cases.txt`, one per category that needs a tool:

| case | category | why |
|---|---|---|
| `order-004` | `order_lookup` | `get_order` on the order path, with a persona that asks for a confirmation after the status |
| `exchange-001` | `exchange` | `get_order` then `start_exchange`, the write path |
| `scheduling-001` | `scheduling` | `list_slots` then `book_slot`, the dependent two-step path |

Every conversation runs the same loop with the simulated customer of
`bench/customer/customer.py`: the customer writes a message, the adapter sends
it and returns the reply, the customer reads the reply and writes the next
message, and the loop stops when the customer signals the end (BENCH-18) or the
case turn cap is reached. The number of turns therefore varies between
conversations and harnesses; `result.json` records the real count and the end
reason for every conversation.

A conversation with a single assistant turn fails the smoke: it shows that the
adapter did not conduct the conversation.

For every conversation `run_smoke.py` validates the `turns.jsonl` and
`conversations.jsonl` written by the adapter against `bench/measure/schema.py`,
checks the join on `(case_id, harness, run)`, checks that `total_wall_ms` is the
sum of the turn `wall_ms` values, saves the customer `transcript.json` and calls
`bench/judge/judge.py` for one verdict in the
`{case_id, harness, run, resolved, correct, reason}` shape.

`result.json` has these sections:

- `harnesses`: endpoint, model, temperature, native function calling, engine
  clock and seed support of each adapter;
- `cases`: the three chosen cases and why;
- `turns` and `end_reasons`: assistant turns and why the conversation stopped,
  per case and harness;
- `records`: endpoint, model, tools, turn count, input and output tokens and
  total wall time, side by side, per case and harness;
- `clocks`: the `wall_ms` client clock and the `internal_ms` engine clock of
  every turn, side by side, with the sum check;
- `judge`: the nine verdicts;
- `comparable`: the booleans the smoke proves, plus `problems` and
  `not_comparable`.

## What is not comparable

The smoke records the gaps instead of hiding them:

- `internal_ms` is `timings_json.total_ms` on the POP Harness and `null` on Dify
  and Typebot, which expose no engine counter; `wall_ms` is the client clock on
  all three.
- No adapter sends a seed; the comparison fixes the model, temperature and
  tools instead.
- Typebot's SDK drops the temperature field, so the local request shim sets it
  to `0` before the provider call; the endpoint, model and tool declaration are
  unchanged.
- The three harnesses in this smoke all have native function calling. If a
  platform ever lacks it, the harness is listed in `comparable.not_comparable`.

## Prerequisites

The smoke calls the adapters of BENCH-06, BENCH-07 and BENCH-08; it rewrites
none of them.

- The POP Harness binary is at `~/.cache/poph-local-stack/poph` with data under
  `~/.cache/poph-bench`. Do not build the Rust tree: the adapter starts the
  binary itself.
- The provider key is read by the adapters, the customer and the judge from
  `~/.secrets/opencode-go-bench` or from the environment. It is never printed
  or written. The POP Harness also needs the Typesafe key for the Jev gate.
- Docker is running with the Dify and Typebot stacks of the sibling worktrees.

### Start the two competitor stacks

The stacks are stopped between waves. Bring the existing containers up; do not
run either `setup.sh`, which would rebuild the application and the bot and
break the configured `.state`.

```sh
WORKSPACE="$(cd .. && pwd)"

(cd "$WORKSPACE/bench-07/bench/adapters/dify" && \
  docker compose --env-file .state/stack.env up -d --wait)

(cd "$WORKSPACE/bench-08/bench/adapters/typebot" && \
  docker compose -f docker-compose.yml up -d)
```

Check that `http://127.0.0.1:18778/health` and
`http://127.0.0.1:18779/health` answer and that `bench07-dify-api-1` is healthy.
The POP Harness mock API is started by its adapter on `18777`; do not start
another one.

### Point the adapters at the live state

Dify and Typebot keep the application key, the bot token and the call log in a
`.state` directory created by the earlier waves. The smoke reads the newest
complete Dify `.state` next to this worktree (it needs `app-key` and
`stack.env`) automatically; pass it explicitly when there are several:

```sh
python3 bench/smoke/run_smoke.py --out /tmp/bench-09 \
  --dify-state-dir ../bench-07/bench/adapters/dify/.state
```

The Typebot adapter resolves `.state` from its own directory, so link the live
one and keep the link out of git:

```sh
ln -s "$WORKSPACE/bench-08/bench/adapters/typebot/.state" bench/adapters/typebot/.state
printf '%s\n' '/bench/adapters/typebot/.state' >> "$(git rev-parse --git-path info/exclude)"
```

`git status --short` must not show `.state` before a commit.

## Run it

```sh
python3 -m unittest discover -s bench/smoke -v
python3 bench/smoke/run_smoke.py --out /tmp/bench-09
python3 -c "import json;d=json.load(open('/tmp/bench-09/result.json'));print(d['harnesses']);print(d['cases']);print(d['comparable'])"
```

The runner writes one directory per case and harness under `--out`, each with
`turns.jsonl`, `conversations.jsonl` and `transcript.json`, then writes
`result.json` and `verdicts.jsonl` at the root. It exits with `0` only when
`comparable.all` is true. `result.json` at the root of this directory is the
snapshot of the recorded smoke run.
