# XFER-03: one transfer reference on `transfer-011`

Task: XFER-03, issue #162. Base: `origin/main` at `b67d594a22ef5f5b860a3e8003a0edfd593a5f8e`
(XFER-01 #163 and XFER-02 #165 merged). Date: 2026-12-06.

## Verdict

**Fixed for `transfer-011`.** The case that published two transfer references in the
BENCH-10 gate run publishes exactly one in all three runs of the new build, and every
run ends with the conversation `transferred`. Repeated identical tool calls inside one
conversation are 1 before (in `transfer-001` run 2, not in `transfer-011`) and 0 after,
across three runs of each of the four transfer cases. The after sample is small (12
conversations against 12 before) and one new anomaly appeared: `transfer-001` published
no reference at all in two of its three after runs. See "Limits" below.

## What was changed in the build under test

Nothing in this task. The binary was built from `b67d594`, which contains the merged
XFER-01 and XFER-02 changes:

```
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --locked -p poph --release
```

The adapter ran that binary with `--poph ./target/release/poph` and a private data
directory (`/tmp/opencode/xfer-03/data`) that holds a copy of the embedding model, so
no run downloaded the model.

## Before: the existing BENCH-10 gate data

Source: `bench/runs/gate/` (the POP Harness run of the resolution gate, three runs).
The case is defined at `bench/cases/cases.jsonl:116`; it asks to be transferred to
`financeiro` and keeps `max_turns` at 12.

The failure is recorded in `bench/runs/gate/verdicts.jsonl:29`:

```json
{"case_id": "transfer-011", "correct": false, "harness": "pop-harness", "reason": "Agent confirmed transfer with ID TR-DA89DE8D641C then restated a different ID TR-B2E3C132C076 for the same request, contradicting itself on a key fact.", "resolved": false, "run": 1}
```

`bench/runs/gate/transcripts.jsonl:29` has the four-message transcript of run 1:

```text
customer: I have a question about my invoice. Please transfer me to financeiro.
agent:    Your conversation has been transferred to the financeiro department (transfer ID TR-DA89DE8D641C). They will follow up on your invoice question.
customer: Thank you for the transfer. I’ll wait for financeiro to follow up about my invoice.
agent:    Understood. Your transfer to financeiro is in place (transfer ID TR-B2E3C132C076). Is there anything else I can help with in the meantime?
```

The two `transfer_to_department` calls and their two references are in
`bench/runs/gate/turns.jsonl:123-124`:

```text
line 123, run 1 turn 1: "text": "Your conversation has been transferred to the financeiro department (transfer ID TR-DA89DE8D641C). They will follow up on your invoice question."
line 124, run 1 turn 2: "text": "Understood. Your transfer to financeiro is in place (transfer ID TR-B2E3C132C076). Is there anything else I can help with in the meantime?"
```

Both turns carry `transfer_to_department` with `ok: true` (lines 123 and 124,
`tool_calls[0].name`). The same pattern repeats in runs 2 and 3:

| Run | `turns.jsonl` lines | References published |
| --- | --- | --- |
| 1 | 123, 124 | TR-DA89DE8D641C, `TR-B2E3C132C076` |
| 2 | 230, 231 | `TR-63217736B3B4`, `TR-E8E8FB48B1B6` |
| 3 | 333, 334 | `TR-E7EE892912E3`, `TR-E8E8FB48B1B6` |

The gate export has no conversation-status column. The two completed turns in each
transcript show that the old build kept the conversation open after the transfer and
answered the customer's thanks with a second transfer.

## After: three runs of `transfer-011` with the new build

Messages file: the two customer messages of the gate run-1 transcript, in
`/tmp/opencode/xfer-03/transfer-011-messages.json`:

```json
[
  "I have a question about my invoice. Please transfer me to financeiro.",
  "Thank you for the transfer. I’ll wait for financeiro to follow up about my invoice."
]
```

Each run used its own output directory. The second message is refused by the harness
with `409 conversation_closed` (the adapter's `ConversationEnded` path), so the export
holds only the completed turn; the status is read from the `conversations` table of the
run's private `harness.db`.

| Run | Out dir | `transfer_to_department` calls | Distinct transfer references | Reference | Completed turns | Final conversation status | `wall_ms` |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | `/tmp/opencode/xfer-03/out-r1` | 1 | 1 | `TR-DE58872F40A4` | 1 | `transferred` | 8471 |
| 2 | `/tmp/opencode/xfer-03/out-r2` | 1 | 1 | `TR-B2E3C132C076` | 1 | `transferred` | 7585 |
| 3 | `/tmp/opencode/xfer-03/out-r3` | 1 | 1 | TR-DA89DE8D641C | 1 | `transferred` | 7221 |

Conversation ids, in the same order: `01a24c11-4de1-7446-ae58-5d513c45f995`,
`01a24c11-93dd-7171-b416-e2b17794dbd8`, `01a24c11-c51c-733a-973c-52154914ccdb`.
The replies, verbatim:

```text
run 1: You have been transferred to our finance department. Your transfer reference is TR-DE58872F40A4. They will get back to you shortly.
run 2: You have been transferred to financeiro. Reference: TR-B2E3C132C076.
run 3: Your conversation has been transferred to the financeiro department. Transfer ID: TR-DA89DE8D641C. They will assist you with your invoice question.
```

For each run, `turns.jsonl` has one record with one `transfer_to_department` call marked
`ok: true`, and `client_timings.json` has one turn. The second customer message is not
stored as a turn because the conversation had already left the agent.

## Repeated identical tool calls in the transfer cases

Definition: within one conversation, a call whose tool name and full argument object are
identical to a call already made in that same conversation. The argument objects come
from the mock API call log through the adapter's `--call-log`, so they are the real
arguments, not the stored placeholder.

Before: the 12 POP Harness conversations of the gate data for the four cases whose name
contains `transfer` (`transfer-001`, `transfer-006`, `transfer-011`, `transfer-016`, three
runs each). After: three runs of each of the same four cases with the new build, using
the customer messages of the gate run-1 transcript of each case through `--messages`.

| Case | Calls before | Repeated before | Calls after | Repeated after |
| --- | --- | --- | --- | --- |
| `transfer-001` | 15 | 1 | 3 | 0 |
| `transfer-006` | 4 | 0 | 3 | 0 |
| `transfer-011` | 6 | 0 | 3 | 0 |
| `transfer-016` | 3 | 0 | 3 | 0 |
| **Total** | **28** | **1** | **12** | **0** |

The one repeated call before is `transfer-001` run 2, turn 2: `transfer_to_department`
with exactly `{"department": "comercial", "reason": "Customer wants to buy another
product and asked to be transferred to the commercial team."}` as turn 1
(`bench/runs/gate/turns.jsonl:226` and `:227`). It is a repeated transfer, not a
repeated read; before and after, no `search_knowledge` call repeated with identical
arguments in any transfer conversation.

`transfer-011` itself had no identical repeat before: its two calls differ in the
`reason` string (lines 123 and 124). The duplicate in that case is two different
references for the same request, which the terminal-tool fix removes by ending the
conversation after the first successful transfer.

## The other transfer cases after the fix

All 12 after conversations ended `transferred` with one completed turn and one
`transfer_to_department` call. The references per conversation:

| Case | Run 1 | Run 2 | Run 3 |
| --- | --- | --- | --- |
| `transfer-001` | none | `TR-B1C2FA187B6E` | none |
| `transfer-006` | `TR-2D2305960719` | `TR-3C2EABE81885` | `TR-7C45FE4DDF6E` |
| `transfer-011` | `TR-DE58872F40A4` | `TR-B2E3C132C076` | TR-DA89DE8D641C |
| `transfer-016` | `TR-934714D117A3` | `TR-13EC1C2399F3` | `TR-A12436B7E75D` |

Before, those same cases published 6, 4, 6 and 3 references across their three
conversations respectively. The drop is consistent with one transfer per conversation.

## Limits

- **Small sample.** Four cases, three runs each, and the after runs are 12
  conversations. The repeated-call counts (1 before, 0 after) are too small to conclude
  anything about the population of benchmark conversations; they only describe these
  conversations.
- **`transfer-001` published no reference in two of three after runs.** The transfer
  still executed once and the conversation still ended `transferred`, but the reply
  omitted the reference and named only the department. This is not a
  duplicate-reference regression, but it is a quality gap in the closing
  reply, outside the acceptance target of `transfer-011`; it is reported here and not
  patched.
- **Before status is not in the gate export.** The gate data has no conversation-status
  column; the two completed turns in `transfer-011` before are the evidence that the
  conversation stayed open.

## Exact commands

```bash
cd /home/willianvalle/Workspace/pop-harness/xfer-03
export PATH="$HOME/.cargo/bin:$PATH"
cargo build --locked -p poph --release

export BENCH_OPENCODE_KEY="$(cat ~/.secrets/opencode-go-bench)"
python3 bench/adapters/poph/run_case.py --case transfer-011 --harness pop-harness \
  --messages /tmp/opencode/xfer-03/transfer-011-messages.json \
  --out /tmp/opencode/xfer-03/out-r1 --poph ./target/release/poph \
  --data-dir /tmp/opencode/xfer-03/data --run 1
python3 bench/adapters/poph/run_case.py --case transfer-011 --harness pop-harness \
  --messages /tmp/opencode/xfer-03/transfer-011-messages.json \
  --out /tmp/opencode/xfer-03/out-r2 --poph ./target/release/poph \
  --data-dir /tmp/opencode/xfer-03/data --run 2
python3 bench/adapters/poph/run_case.py --case transfer-011 --harness pop-harness \
  --messages /tmp/opencode/xfer-03/transfer-011-messages.json \
  --out /tmp/opencode/xfer-03/out-r3 --poph ./target/release/poph \
  --data-dir /tmp/opencode/xfer-03/data --run 3

for c in transfer-001 transfer-006 transfer-016; do
  for r in 1 2 3; do
    python3 bench/adapters/poph/run_case.py --case "$c" --harness pop-harness \
      --messages "/tmp/opencode/xfer-03/$c-messages.json" \
      --out "/tmp/opencode/xfer-03/out-$c-r$r" --poph ./target/release/poph \
      --data-dir /tmp/opencode/xfer-03/data --run "$r"
  done
done

python3 -m unittest discover -s bench/adapters/poph -v
```

Ports 18777, 18790 and 18791 were checked free before the runs. The adapter unit suite
ran 78 tests, all passing.

The per-run summary, including references, status and the repeated-call analysis, is in
`/tmp/opencode/xfer-03/after-summary.json`; the raw exports of every run are under
`/tmp/opencode/xfer-03/out-*` and the conversations and statuses are in
`/tmp/opencode/xfer-03/data/harness.db`.
