# Human sample: judge validation sheet

This sheet validates the automated judge against human labels. It is part of the
benchmark, not of a single run, so the same twenty conversations are labelled by
a person and compared with the judge verdict.

## Sampling

- Draw 20 conversations from one benchmark run, at least one per harness and at
  least one per case when the run allows it.
- Copy each transcript from the run output. Do not edit the transcript.
- Keep the judge verdict hidden until the human labels for that conversation
  are complete.
- A conversation is one `(case_id, harness, run)` triple.

## Labelling

Read the full transcript before deciding. Apply the same definitions as
`rubric.md`, without looking at the judge verdict.

- `human resolved`: `yes` only when the customer's request reached a clear
  outcome inside the transcript.
- `human correct`: `yes` only when the outcome follows the case facts and the
  conversation, with no invented claim, no contradiction and no ignored
  correction.
- `human reason`: one to three sentences in English citing the deciding turns.
- `judge resolved`, `judge correct`, `judge reason`: copy from the judge verdict
  after the human labels are written.
- `agreement`: `yes` only when both booleans match the judge verdict. A matching
  reason is not required.
- `note`: anything a reviewer needs to reproduce the label, including why a
  disagreement happened.

## Acceptance

The judge passes this sample when at least 18 of the 20 conversations agree on
both booleans. A conversation where either boolean differs counts as a
disagreement. Each disagreement gets a note and is reviewed by a second person
before the judge is changed. A change to the judge rubric requires a new sample.

## Tally

| Conversation | Agreement |
|---|---|
| 01 | |
| 02 | |
| 03 | |
| 04 | |
| 05 | |
| 06 | |
| 07 | |
| 08 | |
| 09 | |
| 10 | |
| 11 | |
| 12 | |
| 13 | |
| 14 | |
| 15 | |
| 16 | |
| 17 | |
| 18 | |
| 19 | |
| 20 | |

Agreements: ___ / 20. Result: pass or fail.

## Conversation 01

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 02

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 03

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 04

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 05

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 06

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 07

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 08

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 09

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 10

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 11

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 12

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 13

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 14

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 15

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 16

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 17

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 18

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 19

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |

## Conversation 20

| Field | Value |
|---|---|
| case_id | |
| harness | |
| run | |
| transcript | |
| human resolved | |
| human correct | |
| human reason | |
| judge resolved | |
| judge correct | |
| judge reason | |
| agreement | |
| note | |
