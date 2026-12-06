# Open benchmark report: the resolution gate failed

## 1. The gate failed

This is the report of a gate that failed, not of a completed benchmark. The
thirty-case resolution gate ran three times on each of three harnesses with the
same model and the same fixed business API. The POP Harness median resolution
rate was **56.7%**, below the **60.0%** floor. Dify reached 76.7% and Typebot
63.3%. The pre-registered abandonment criterion fired: the 150-case full round,
BENCH-11, was marked `dropped` and did not run. There is no `bench/runs/full/`
directory, and this report does not present one.

The gate result is published as it came out. The complete data set is the
thirty cases, three runs and three harnesses: **270 conversations** and
**1,061 assistant turns**, all of them in `bench/runs/gate/` and summarized in
`bench/runs/gate-result.json`.

| Harness | Run 1 | Run 2 | Run 3 | Median resolution | Overall resolution | Median correct |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| POP Harness | 70.0% | 56.7% | 50.0% | **56.7%** | 58.9% | 60.0% |
| Dify | 73.3% | 83.3% | 76.7% | **76.7%** | 77.8% | 90.0% |
| Typebot | 50.0% | 63.3% | 63.3% | **63.3%** | 58.9% | 63.3% |

The gate number is the median of the three run rates, not the pooled rate.
That is why POP Harness and Typebot share the same 58.9% pooled resolution rate
while their medians differ: POP Harness fell from 70.0% to 50.0% across the
three runs, and Typebot rose from 50.0% to 63.3%. The floor applies to the
median.

Resolved conversations: 53 of 90 for POP Harness, 70 of 90 for Dify and 53 of
90 for Typebot. Conversations that ended at the twelve-turn cap rather than on
the customer's end signal: 5 for POP Harness, 4 for Dify and 7 for Typebot. A
single-turn conversation would be a failed conversation; there were none.

## 2. What was measured

The primary metric is the mean, over the **resolved conversations only**, of
the total client wall time and of the input plus output tokens of a
conversation. The resolution rate and the correct rate are published beside it,
because a mean over successful conversations hides the price of failure. A
second view divides the wall time and tokens of **all** conversations by the
number of resolved conversations; it is a counterpoint, not the headline.

`wall_ms` is the same clock for the three harnesses: the time the simulated
client sees around a turn request and its wait for the reply. The engine time
of the POP Harness is `internal_ms` (`timings_json.total_ms`); Dify and Typebot
expose no engine counter, so their `internal_ms` is `null`. No number in the
primary table comes from the POP Harness engine clock.

The whole gate ran on 2026-12-06, a Sunday, from 03:41:15Z to 06:24:01Z, outside
the provider's doubled-price windows. The model under test was
`deepseek-v4.1-flash` (canonical `deepseek/deepseek-v4.1-flash-1017`) through
the OpenAI-compatible endpoint `https://opencode.ai/inference/go/openai/v1`,
with temperature 0. The simulated customer used the same model, temperature 0
and seed 20251205. The judge was `muse-spark-1.3-contributor`, temperature 0,
`max_tokens` 4000 and `reasoning_effort` `minimal`.

## 3. The primary table

All values below are from the gate data. The full table, including every
category, the input and output token split, the per-run values and the second
cost view, is in [`table.md`](table.md).

| Harness | Resolved / conversations | Median resolution | Correct rate (median) | Time per resolved (ms) | Input tokens per resolved | Output tokens per resolved | Total tokens per resolved | Turns to resolve (mean) | Re-ask rate | Cache-read tokens | Engine time per turn (ms) |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| POP Harness | 53 / 90 | 56.7% | 60.0% | 19,720.5 | 6,495.6 | 553.1 | 7,048.7 | 3.2 | 0.0% | 0 | 6,468.8 |
| Dify | 70 / 90 | 76.7% | 90.0% | 11,342.2 | 6,743.0 | 507.1 | 7,250.1 | 4.0 | 0.0% | 0 | `null` |
| Typebot | 53 / 90 | 63.3% | 63.3% | 8,108.1 | 5,600.5 | 498.0 | 6,098.5 | 2.9 | 0.0% | 0 | `null` |

The same data as a second view — every conversation in the numerator, the
resolved conversations in the denominator:

| Harness | Wall ms per resolved | Input tokens per resolved | Output tokens per resolved | Total tokens per resolved |
| --- | ---: | ---: | ---: | ---: |
| POP Harness | 44,600.5 | 14,768.9 | 1,480.8 | 16,249.7 |
| Dify | 14,922.3 | 8,728.0 | 696.3 | 9,424.4 |
| Typebot | 22,181.9 | 13,503.7 | 1,456.4 | 14,960.1 |

The second view makes the gap larger, not smaller: when the failed
conversations are charged to the harness that failed them, POP Harness needs
44.6 seconds and 16,249.7 tokens per resolved service, against 14.9 seconds and
9,424.4 tokens for Dify and 22.2 seconds and 14,960.1 tokens for Typebot.

## 4. What the numbers support

The numbers do not support the target sentence. On the two axes that matter
they point the other way for POP Harness against at least one competitor, and
the gate itself says the benchmark may not proceed to the full round.

- **Resolution.** POP Harness resolved 58.9% of the 90 conversations (53), Dify
  77.8% (70) and Typebot 58.9% (53). Against Dify, POP Harness resolved 18.9
  percentage points fewer conversations; against Typebot it resolved the same
  pooled share, but its median run was 56.7% against 63.3%, so it still missed
  the floor while Typebot passed it.
- **Time per resolved service.** POP Harness took 19,720.5 ms, Dify 11,342.2 ms
  and Typebot 8,108.1 ms. POP Harness took **73.9% more time than Dify** and
  **143.2% more time than Typebot** on the conversations each one resolved.
- **Tokens per resolved service.** POP Harness used 7,048.7 tokens, Dify
  7,250.1 and Typebot 6,098.5. POP Harness used **2.8% fewer tokens than Dify**
  but **15.6% more tokens than Typebot**.
- **Total cost to resolve everything.** POP Harness needed 44,600.5 ms and
  16,249.7 tokens per resolved service, Dify 14,922.3 ms and 9,424.4 tokens, and
  Typebot 22,181.9 ms and 14,960.1 tokens. The failure cost is charged to the
  harness that produced it.

The only axis where POP Harness is ahead of one competitor is tokens per
resolved service against Dify, by 2.8%, while resolving 18.9 points fewer
conversations and taking 73.9% more time. That is not a basis for the target
sentence, which claims less time and fewer tokens than both Dify and Typebot.
The honest sentence is in section 7.

## 5. Limitations, stated rather than hidden

### 5.1 The judge and the simulated customer

The judge is `muse-spark-1.3-contributor`. The provider's model metadata
retrieved on 2026-12-06 reports `open_weights: false`, so the judge is not an
open-weight model. It is a contributor model that trains on prompts and
completions; the conversations it judged are synthetic, but the disclosure
still matters. The judge belongs to another model family and another vendor
than the model under test, which is the mitigation for judge bias.

The simulated customer is the **same model as the system under test**,
`deepseek-v4.1-flash`. It receives only the case persona, the case facts and
the conversation so far; it never sees the harness system prompt, the tools or
the instructions. Its first message is fixed per case and identical for every
harness, and it stops on its own end signal or at twelve turns. The customer's
behaviour can still contaminate the measurement in both directions: a customer
that gives up early lowers every harness's resolution, and a customer that
repeats itself inflates the turn count. The turn count and the re-ask rate are
published for that reason. The customer is seeded (`20251205`) and the systems
under test are not, which is a real asymmetry.

### 5.2 Sampling: temperature and seed

All three systems under test send temperature 0. The POP Harness does **not**
send a seed to the provider; Dify's OpenAI-compatible plugin has no seed
parameter, and Typebot's OpenAI block has none either. The simulated customer
does send seed 20251205. Temperature 0 is therefore the only sampling control
shared by the three systems under test, and it is not a determinism guarantee.
Run-to-run differences in the gate come from the provider and from the
conversation path, not from a seed that was silently changed.

### 5.3 Native function calling and non-comparable cases

All three platforms call functions natively, so no case is marked
`not_comparable` and all 30 cases count for all three harnesses. The evidence
is the published configuration and the measured calls, not a claim:

| Harness | Evidence of native function calling | Calls observed |
| --- | --- | ---: |
| POP Harness | Six HTTP tools in `bench/adapters/poph/tools.toml`, enabled in `agent-instructions.json`; every turn records the six in `tools_offered`; tool arguments come from the shared mock API call log. | 311 |
| Dify 1.13.3 | Agent app with `agent_mode.strategy: function_call` in `bench/adapters/dify/app-dsl.yml`; the official Agent node documentation describes passing tool definitions through the native `tools` parameter; `api/core/agent/fc_agent_runner.py` invokes the model with `tools`; stored agent thoughts contain tool calls. | 172 |
| Typebot 3.19.1 | The `openai` block declares six `type: "function"` tools in `bench/adapters/typebot/bot.json`; `parseTools.ts` and `runChatCompletion.ts` pass them to the AI SDK `generateText`; each tool has a server-side body. | 345 |

If a platform had no native function calling, the tool cases would have been
marked not comparable for it. That did not happen here. What did happen is a
schema difference inside Dify, described in 5.6.

### 5.4 Variance between runs

The gate ran each case three times. At turn 1, the within-case standard
deviation of client wall time across the three runs was 742.9 ms for POP
Harness, 669.7 ms for Dify and 675.0 ms for Typebot. At turn 2 it was 1,773.8
ms, 922.8 ms and 950.6 ms. The full turn-by-turn table is in
[`methodology.md`](methodology.md#variance-between-runs). The run-level
resolution spread is 20.0 points for POP Harness (70.0% to 50.0%), 10.0 points
for Dify and 13.3 points for Typebot. The gate decision is a hard floor on the
median, not a significance test; the spread is published so a reader can see
how much of the gap is run noise and how much is the harness.

### 5.5 What the meter does not expose

`internal_ms` is `null` for Dify and Typebot because neither platform exposes
an engine counter; it is present for all 336 POP Harness turns. `jev` is
`null` for Dify and Typebot because neither has a gate layer. Cache-read tokens
and reasoning tokens are recorded as `0` for all three harnesses because the
schema requires an integer and no adapter exposes those counters; that is a
missing measurement, not evidence that no cache was read. The re-ask count is
`0` for all 270 conversations for the same reason: no adapter implements a
re-ask detector. The report therefore publishes 0.0% but does not use it to
claim that no customer repeated a question. `judge` is `null` in
`conversations.jsonl`; the verdicts live in `verdicts.jsonl`, joined on the same
key.

The POP Harness stores no separate cache-read counter, so its cache tokens are
0 even if the provider cached a prefix. Dify's usage object carries prices and
one latency but no cache detail; Typebot reads prompt and completion tokens
from its own session row and saves no cache field. Cache efficiency is
therefore not comparable in this round.

### 5.6 Protocol differences, one by one, with the source

1. **Typebot 3.19.1 does not send temperature 0 natively.** The bundled AI SDK
   treats `deepseek-v4.1-flash` as a reasoning model and drops the temperature
   setting, logging that temperature is not supported for reasoning models.
   The benchmark protocol fixes temperature 0 for every harness, so the
   Typebot adapter's preload shim (`bench-header.cjs`, loaded by
   `builder-entrypoint.sh`) sets `temperature: 0` in the request body. It
   changes no URL, model, message list or tool schema. Source:
   `bench/adapters/typebot/README.md` and `bench/adapters/typebot/bench-header.cjs`.
2. **Dify 1.13.3 imports the custom API tool without JSON Schema `enum` and
   `additionalProperties`.** The importer keeps type, description, default and
   required flag, so `transfer_to_department.department` reaches the model as a
   free string instead of the four contract values; the description still
   enumerates them. Source: `bench/adapters/dify/README.md`,
   `bench/adapters/dify/app-dsl.yml` and Dify's
   `api/core/tools/utils/parser.py`.
3. **No system under test sends a seed.** The POP Harness OpenAI client sends
   only temperature 0; Dify's plugin 0.0.87 has no seed parameter; Typebot's
   `Create chat completion` options have no seed field. The customer sends
   seed 20251205. Source: `bench/adapters/poph/README.md`,
   `bench/adapters/dify/README.md` and `bench/adapters/typebot/README.md`.
4. **The `x-opencode-session` header arrives by a different path on each
   platform.** The POP Harness uses a local relay (`chat_relay.py`) that
   forwards the request and adds the header; Dify uses the compatible plugin's
   `extra_headers` parameter with one application-level session id; Typebot
   uses the same fetch shim that fixes temperature and adds a fixed session id.
   All three workarounds are declared in the adapter documentation. Source:
   the three adapter READMEs.
5. **The judge sends `reasoning_effort: minimal`.** The provider's metadata for
   `muse-spark-1.3-contributor` lists the levels `minimal`, `low`, `medium`,
   `high` and `xhigh`; the model under test `deepseek-v4.1-flash` lists `low`,
   `high` and `max`. The judge therefore sends a level its own model declares,
   and all 270 verdicts came back schema-valid, which is the operational proof
   that `minimal` was accepted. The parameter is recorded in
   `bench/judge/judge.py`; the metadata was read from the provider's
   `/models` endpoint on 2026-12-06 and no key is reproduced here.
6. **The Jev exists only in the POP Harness.** It is a gate layer in front of
   the model, with its own external latency and its own decisions to skip work.
   All 336 POP Harness turns carry a decision from gate G3: 216 `base`, 77
   `nada` and 43 `tudo`. Twenty-eight of those turns recorded zero input and
   zero output tokens, consistent with the closing path that makes no model
   call; they stay in the POP Harness totals, so the Jev's benefit is credited
   to POP Harness and its latency is charged to POP Harness. The committed
   snapshot does not include `jev_calls.jsonl`, so the Jev latency cannot be
   separated from `internal_ms` and `wall_ms`; it is inside the primary number.
   No POP Harness run lacked the Jev key: every turn has a decision, not the
   `missing_typesafe_key` marker.

### 5.7 Other limits

The sample is 30 cases and three runs, not the 150-case round; a single case
changes the resolution rate by 3.3 points. The judge is an LLM, and its
verdicts carry their own error. There is no human-labelled sample in this
snapshot. The Dify and Typebot stacks ran on the same machine as the POP
Harness instance, and the gate ran on one workstation, not a controlled
cluster. Rasa is not in the round. The gate's decision is a stop decision for
this benchmark, not a claim about production traffic at scale.

## 6. Where the data is and how to check every number

The raw data is published in the repository, next to this report:

- `bench/runs/gate/turns.jsonl` — one assistant turn per line;
- `bench/runs/gate/conversations.jsonl` — one conversation per line;
- `bench/runs/gate/conversations-index.jsonl` — the conversation index with
  category, verdict result, end reason and cost;
- `bench/runs/gate/transcripts.jsonl` — the messages the judge read;
- `bench/runs/gate/verdicts.jsonl` — one verdict per conversation;
- `bench/runs/gate/manifest.json` — the case list and the counts;
- `bench/runs/gate-result.json` — the gate decision, the windows, the quota and
  the recorded recovery.

Every record joins on `(case_id, harness, run)`. `table.md` is generated from
those files by `metrics.py`; `test_report.py` re-renders it and fails if one
number differs. `test_metrics.py` recomputes the rates, the medians and the
resolved-only means independently and compares them with `gate-result.json`.
The commands are in [`README.md`](README.md).

## 7. The sentence the numbers support

With the same model, the POP Harness did not resolve services with less time and
fewer tokens than Dify and Typebot: it resolved 58.9% of the gate conversations
against 77.8% for Dify and 58.9% for Typebot, took 73.9% more time per resolved
service than Dify and 143.2% more than Typebot, used 2.8% fewer tokens than
Dify but 15.6% more than Typebot, and its median resolution rate of 56.7% is
below the 60.0% floor, so the full benchmark round was not run and no
comparative efficiency claim is published.
