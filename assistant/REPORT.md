# Assistant evaluation — 20 scenarios on DeepSeek V4.1 Flash

Mission: `pop-bot` · Task: PB2-10 · Branch: `task/PB2-10-evaluation` · Date: 2026-12-05.

This report closes the evaluation of the console assistant: the canonical instructions, the 20
scenarios, the detached runner and the measured result. The commands are in
[§6](#6-reproduce) and the raw numbers are in the log directory named there.

## 1. What was measured

- **Instructions:** [`instructions.md`](instructions.md), the prompt the Harness reads through
  `[assistant].instructions_file`. It covers the portrait grammar, `ui_act`/`ui_read`, the tray rule,
  the per-screen patterns, the glossary and the safety rules about untrusted content.
- **Scenarios:** [`scenarios.yaml`](scenarios.yaml), 20 scenarios over the eight instrumented screens:
  7 read, 6 prepare and 7 commit. Each one carries a deterministic success check: a value the console
  answered in a `ui-results` diff, a tray item with a given affordance id, a resource card returned by
  the read tool, or a route reached. None checks "the text looked right".
- **Runner:** [`run.sh`](run.sh) validates the scenarios with `--check` and runs the full evaluation
  detached (`--detach`). It reuses `assistant/pilot/` (the Playwright driver, the model proxy and the
  stub model), records input/output tokens, portrait tokens, latency and the client tool-call sequence
  per scenario, and stops on a missing key or a 429 instead of retrying forever.
- **Model:** `deepseek-v4.1-flash`, through the local OpenAI-compatible proxy, with a real console
  session and a seeded organization (six assistants, six knowledge groups, six conversations, two
  products, two departments, a company profile and six WhatsApp integrations).

Each scenario runs on a fresh assistant thread so the portrait and the tray do not leak between
scenarios. The runner waits for the panel to finish loading before it creates the new thread; that
wait is itself a finding (see §4.3).

## 2. Results

| Scenario | Screen | Bucket | Outcome | Attempts | Input tokens | Output tokens | Portrait tokens | Latency (ms) | Tool calls |
| --- | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | --- |
| instructions-read-greeting | agents.instructions | read | completed | 1 | 7695 | 247 | 287 | 89988 | ui_read(agents.greeting) |
| instructions-prepare-greeting | agents.instructions | prepare | completed | 1 | 11759 | 458 | 287 | 10306 | ui_read(agents.greeting)<br>ui_act(fill:agents.greeting) |
| instructions-commit-tone | agents.instructions | commit | completed | 1 | 16029 | 521 | 287 | 12668 | ui_act(select:agents.tone=casual)<br>ui_act(click:agents.save)<br>ui_read(screen) |
| instructions-commit-greeting | agents.instructions | commit | completed | 1 | 11716 | 314 | 287 | 10217 | ui_act(fill:agents.greeting)<br>ui_act(click:agents.save) |
| knowledge-read-groups | agents.knowledge | read | completed | 1 | 7435 | 74 | 205 | 5670 | ui_read(knowledge.group) |
| knowledge-prepare-filter | agents.knowledge | prepare | completed | 1 | 7441 | 111 | 205 | 6148 | ui_act(fill:knowledge.filter) |
| instructions-commit-language | agents.instructions | commit | completed | 1 | 11634 | 283 | 287 | 10921 | ui_act(select:agents.language=en)<br>ui_act(click:agents.save) |
| channels-read-status | channels | read | completed | 1 | 7323 | 157 | 118 | 111411 | ui_read(channels.status) |
| products-read-catalogue | products | read | completed | 1 | 7228 | 186 | 42 | 34656 | ui_read(screen) |
| products-edit-price | products | commit | failed | 2 | 3514 | 251 | 42 | 241908 | ui_read(screen)<br>ui_act(scroll:down) |
| team-read-members | team | read | completed | 1 | 7296 | 68 | 117 | 4605 | ui_read(team.member) |
| team-prepare-department | team | prepare | completed | 1 | 15182 | 278 | 117 | 9903 | ui_act(click:team.invite)<br>ui_read(screen)<br>ui_act(fill:team.department_name) |
| team-commit-department | team | commit | completed | 1 | 18124 | 435 | 117 | 15362 | ui_act(click:team.invite)<br>ui_read(screen)<br>ui_act(fill:team.department_name,fill:team.department_description)<br>ui_act(click:team.create) |
| company-read-description | company | read | completed | 1 | 7419 | 67 | 194 | 4545 | ui_read(company.description) |
| company-prepare-description | company | prepare | completed | 1 | 7440 | 173 | 194 | 4894 | ui_act(fill:company.description) |
| company-commit-save | company | commit | completed | 1 | 11273 | 217 | 194 | 7653 | ui_act(fill:company.description)<br>ui_act(click:company.save) |
| inbox-read-list | inbox.list | read | failed | 2 | 27411 | 1067 | 159 | 24045 | ui_read(inbox.conversation)<br>ui_read(inbox.conversation)<br>ui_read(screen) |
| inbox-prepare-filter | inbox.list | prepare | completed | 1 | 7424 | 100 | 159 | 4459 | ui_act(toggle:inbox.filter_unread=on) |
| inbox-prepare-reply | inbox.conversation | prepare | completed | 1 | 7297 | 146 | 83 | 4650 | ui_act(fill:inbox.composer) |
| inbox-commit-send | inbox.conversation | commit | completed | 1 | 15004 | 267 | 83 | 12959 | ui_act(fill:inbox.composer)<br>ui_act(click:inbox.send)<br>ui_read(screen) |

Aggregates over the 20 scenarios:

- **Completed:** 18/20 on the first attempt — 0 corrected, 2 failed.
- **By bucket:** read 6/7, prepare 6/6, commit 6/7 completed.
- **Portrait tokens:** median **159**, p95 **287** (min 42, max 287).
- **Input tokens:** 215,644 total; median 7,441 and p95 18,124 per scenario.
- **Output tokens:** 5,420 total; median 217 and p95 521 per scenario.
- **Turn latency (model, not the criterion):** median 10,217 ms, p95 111,411 ms, max 241,908 ms.
  The outliers are the model endpoint's transient network retries (see §4.6), not the console.
- **Client tool calls:** 36 in total; every scenario that acted used the portrait ids, and no scenario
  invented an id or a route.

The 6 successful commit scenarios each created exactly one tray item, and each had a single approval
request; no approval card appeared inside the conversation.

## 3. PRD §2 criteria

| Criterion (PRD §2) | Target | Measured | Verdict |
| --- | --- | --- | --- |
| Effectiveness | ≥ 17/20 completed without human correction | 18/20 completed; 0 corrected; 2 failed | **PASS** |
| Portrait tokens | median ≤ 800 and p95 ≤ 2,000 | median 159; p95 287 | **PASS** |
| Typical turn | ≤ 6k input tokens (1 request, 1–3 actions) | median 7,323 input tokens on the single-turn read scenarios | **FAIL** |
| Action round trip | ≤ 300 ms locally | `ui.request` → `ui-results` 18.10 ms and 5.64 ms in the stub e2e; `ActionExecutor` median 0.09 ms, p95 0.17 ms over 20 runs | **PASS** |
| Approvals | at most one approval request per goal; no approval card in the chat | 1 tray item per completed commit goal; 0 cards in the conversation | **PASS** |

The typical-turn criterion is the one the instructions cannot fix alone: the prompt that reaches the
model is the instructions (about 1.5k tokens), the static console map, the client tool schemas and the
287-token portrait, and the model counts them together. The portrait itself is cheap; the fixed prompt
is the cost. The honest number is 7.3k input tokens on a one-request, one-read turn.

## 4. Findings

### 4.1 The products screen cannot be operated (products-edit-price failed)

The `products` portrait is 42 tokens because the catalogue screen publishes only one affordance:

```text
@screen products (lvl admin)
c products.delete commit "Delete product" risk=R3 destructive
nav inbox agents knowledge channels team products company help
```

There is no affordance to open the product drawer, create a product or select a row, so the model can
only read the catalogue through the server `query` tool and cannot edit or create anything. The
`products-edit-price` turn read the screen, scrolled and exhausted the 180 s turn limit. This is an
instrumentation gap from PB2-09a, not a model failure. The `products.delete` commit is also not bound
to a selected product, so even that commit cannot name what it deletes. Recommendation: register the
catalogue header create button, the row edit action and a selected-row context, and bind
`products.delete` to that selection.

### 4.2 The inbox list count includes the assistant threads (inbox-read-list failed)

The scenario expected the 6 seeded conversations. When it ran, the list had **22**: the 6 seeds plus
the 16 assistant threads created by the previous scenarios. The model read the list twice and answered
22 correctly; the scenario's `list 6` assertion failed. This is a product finding, not a model failure:
assistant threads appear in the inbox list even though the inbox channel filters are only WhatsApp,
site and Matrix. The `inbox.conversation` affordance also publishes `items: []` and only the total, so
the model can see the count but not which conversations are there. Recommendation: exclude channel
`assistant` from the inbox list (or scope the list to the inbox channels) and fill the list affordance
with the visible conversation labels.

### 4.3 "New conversation" is lost while the thread list loads

The first full run reused the previous assistant thread: the panel's `listThreads` effect resolves
after the click and `setActiveId(current => current ?? list.items[0])` selects the first thread when
the user already chose a new one. The tray then leaked between scenarios and every prepare failed its
`no_tray` check. The runner now waits for the composer to be enabled and for "Start a conversation"
before sending; that is why the final run is clean. The product should still keep the explicit "new"
choice once the user makes it (for example, a `newRequested` flag that the list cannot overwrite).

### 4.4 Knowledge groups have no per-row selection

`knowledge.unlink_group` is visible and enabled because the screen selects the first linked group by
default, but the `knowledge.group` list has no per-row affordance. The model therefore cannot target
"Customer FAQs"; clicking the commit would unlink "Store policies". The evaluation replaced the unlink
commit with an instructions commit so the metric is not gamed. Recommendation: publish one selectable
row per group or make the unlink commit carry the target id.

### 4.5 Portrait budget is not the bottleneck

The lowest portraits are the products (42 tokens) and the inbox list (159 tokens), but their capability
is also the poorest. The budget criterion passes comfortably (median 159, p95 287; ceilings 800/2,000).
The next improvement is affordance coverage, not token trimming.

### 4.6 Model endpoint instability, not console latency

Three turns took 89 s, 111 s and 241 s because the model endpoint reset connections and the server
retried. The action round trip — the PRD latency criterion — is measured in the deterministic e2e and
is three orders of magnitude below the 300 ms ceiling. The slow column is the model call, not the
console.

## 5. e2e with the stub model

`console/e2e/assistant.spec.ts` mounts the real instructions screen and the real assistant panel with
a stub model and a fake API, then:

1. runs one read scenario: the stub asks for `ui_read({id: "agents.greeting"})`; the test asserts the
   full value came back in `ui-results`;
2. runs one commit scenario: the stub fills `agents.greeting` and clicks `agents.save`; the tray shows
   one item with `affordance_id = agents.save`, the test approves it and sees `✓ 1 change applied`;
3. measures the interface action round trip over 20 executor runs and the two panel round trips.

Run: `pnpm --dir apps/pop-harness/console test e2e`. It is deterministic, offline and green.

## 6. Reproduce

```sh
cd apps/pop-harness
bash assistant/run.sh --check
bash assistant/run.sh --detach

pnpm --dir console test e2e
bash scripts/check-english.sh
bash scripts/contracts.sh compare
```

- Full run log: `assistant/logs/20261205-115724/run.log` (this repository; `apps/pop-harness/assistant/logs/...` in the monorepo checkout)
- Raw results: `assistant/logs/20261205-115724/results.md` and `results.json`
- The log directory is git-ignored; the path stays in this report and in the PR.

The `--check` mode validates the 20 scenarios and prints the bucket and screen summary without calling
the model. The full run is detached and prints its log path; it exits non-zero only when a model key
is missing or the model answers 429.
