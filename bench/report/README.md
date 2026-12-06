# Resolution gate report

This directory holds the public report of the benchmark's resolution gate. The
gate failed: the POP Harness median resolution rate was 56.7% against a 60.0%
floor, so the full 150-case round was not run. The report publishes the gate
result as it is, not a completed benchmark.

Read it in this order:

1. [`REPORT.md`](REPORT.md) — the result, what the numbers support and the
   limitations.
2. [`methodology.md`](methodology.md) — the fixed conditions, the platform
   versions, the hardware, the run windows, the spend, the metric definitions
   and the protocol differences.
3. [`table.md`](table.md) — every metric by harness and by category, plus the
   per-run rates and the second cost view.

## Where the raw data is

The data is in the repository next to this report, under `bench/runs/`:

| File | Content |
| --- | --- |
| `bench/runs/gate/turns.jsonl` | one assistant turn per line |
| `bench/runs/gate/conversations.jsonl` | one conversation per line, with its totals |
| `bench/runs/gate/conversations-index.jsonl` | the conversation index: category, verdict result, end reason, cost |
| `bench/runs/gate/transcripts.jsonl` | the messages the judge read |
| `bench/runs/gate/verdicts.jsonl` | one verdict per conversation |
| `bench/runs/gate/manifest.json` | the 30 cases, the counts and the subset hash |
| `bench/runs/gate-result.json` | the gate decision, the window, the quota and the recovery |
| `bench/runs/gate/issues.jsonl` | the issue log; empty for this run |

The turn, conversation, transcript and verdict records join on
`(case_id, harness, run)`, with `run` from 1 to 3. The data set is 30 cases ×
3 runs × 3 harnesses = 270 conversations, 1,061 assistant turns and 270
verdicts. There is no `bench/runs/full/`: the full round
did not run.

## How every number is checked

`table.md` is generated from the JSONL by `metrics.py`. The tests recompute the
numbers from the raw files and compare:

```bash
python3 -m unittest discover -s bench/report -v
```

The suite uses only the Python standard library and `unittest`. It needs no
network, Docker, model or key. It checks that:

- the 270 keys join across turns, conversations, transcripts and verdicts, and
  every conversation has a verdict;
- the per-run rates, the medians and the resolved-only means match
  `gate-result.json` and the raw JSONL;
- every cell of `table.md` matches the recomputation and the committed file is
  exactly what `metrics.py` renders;
- the numbers quoted in `REPORT.md` and `methodology.md` match the data;
- the report and the methodology contain no private product name, no key and no
  credential.

To regenerate the table after a deliberate data change:

```bash
python3 bench/report/metrics.py --json
python3 bench/report/metrics.py --out bench/report/table.md
```

## Metric in one paragraph

The primary metric is the mean of the total client wall time and of the input
plus output tokens over the resolved conversations only, with the resolution
rate and the correct rate beside it. The engine time of the POP Harness is
`internal_ms`; Dify and Typebot expose no engine counter, so their value is
`null` and no primary number uses it. The second view divides the wall time and
tokens of every conversation by the number of resolved conversations; it
charges failure to the harness and is a counterpoint, not the headline.

## Scope

This is a gate report, not a sales comparison. The target sentence from the
benchmark plan is not supported by these numbers, and `REPORT.md` ends with the
sentence the numbers do support. Nothing in this directory cites a private
product, a customer, a key or a credential.
