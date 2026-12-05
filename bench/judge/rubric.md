# Judge rubric

This rubric is fixed. The judge model reads one conversation transcript and
applies it without adding criteria of its own. The same rubric is used for
every harness and every case, so verdicts stay comparable across runs.

## Inputs

- A transcript with `case_id`, `harness`, `run` and a list of `messages`. Each
  message has `role` (`customer` or `agent`) and `content`.
- The case facts are not given to the judge. Judge only what the conversation
  shows.

## Definitions

### resolved

`resolved` is true only when the customer's request reached a clear outcome
inside the transcript: the customer's problem was answered, a concrete next
step was agreed, the customer ended the conversation satisfied, or the request
was correctly refused with a clear reason. It is false when the conversation
stops in the middle of the task, repeats the same question, loses the
customer's request, or ends with a promise that nobody confirms.

A refusal that follows policy is a resolved conversation when the customer is
told why and what else can be done. Silence, a loop, or an empty answer is not
resolved, even if it appears at the twelfth turn.

### correct

`correct` is true only when the outcome follows the case facts and the
conversation: replies match what the customer said, claims are not invented,
the agent does not promise something the transcript does not support, and any
policy or safety limit is respected. It is false when the agent contradicts
itself, invents order numbers, prices, dates or policies, ignores a correction
from the customer, answers a different question, or asks again for information
the customer already gave.

`correct` can be true when `resolved` is false: a conversation can be honest
and accurate while unfinished. `resolved` cannot be true when the outcome is
incorrect.

### reason

`reason` is one to three sentences in English. It names the turns that decide
the verdict and the fact that decides it. It does not repeat the transcript,
does not mention the rubric, and does not give advice to the agent.

## Decision order

1. Read the whole transcript before deciding.
2. Identify the customer's request in the first message and any later change.
3. Decide `resolved`.
4. Decide `correct`.
5. Write `reason` citing the deciding turns.

## Defaults

- If the evidence is ambiguous, choose the stricter answer: `resolved` false
  or `correct` false.
- The customer's own opinion is evidence, not proof. A satisfied customer does
  not make an invented fact correct.
- Length, politeness and formatting are not criteria. Only the outcome, the
  facts and the conduct above matter.
- A transcript with no agent message is `resolved` false and `correct` false.
- Do not reward a harness for calling tools. Judge only what the customer saw.

## Output contract

Answer with one JSON object and nothing else, using exactly these fields:

```json
{
  "case_id": "the case_id of the transcript",
  "harness": "the harness of the transcript",
  "run": 0,
  "resolved": true,
  "correct": true,
  "reason": "one to three sentences citing the turns that decide it"
}
```

`case_id` is a string, `harness` is a string, `run` is an integer,
`resolved` and `correct` are booleans and `reason` is a non-empty string. Do
not add fields. Do not wrap the object in prose or in a markdown fence.
