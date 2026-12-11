# Your first flow

A small flow, from validating an example script to triggering it in the test chat. This tutorial starts
after the [quick start](../../README.md#quick-start): the binary is built, `poph.toml` exists, the secret
variables are set, and an org with an agent exists. In the commands below `poph` means that binary and
`<org-slug>` and `<agent-slug>` stand for the org and agent slugs you created in the quick start; use yours.

The server does not need to be running for the command-line steps. The last step does, and it also needs
the model endpoint configured in the quick start: without it the agent cannot answer, so no turn runs and
the flow never starts.

## 1. Validate the example script

[`tests/flows/examples/confirm_delivery.star`](../../tests/flows/examples/confirm_delivery.star) confirms
the delivery of an order with the customer. Validate it from the repository root:

```bash
poph --config poph.toml flow validate tests/flows/examples/confirm_delivery.star
```

Validation compiles the script and writes nothing; it exits with 1 and shows line and column when the
script does not compile. A valid script is reported as:

```text
tests/flows/examples/confirm_delivery.star: valid script.
```

## 2. Publish it to the org

```bash
poph --config poph.toml --org <org-slug> flow publish tests/flows/examples/confirm_delivery.star
```

The first publication creates the flow and publishes revision 1:

```text
flow `confirm_delivery` created and published as revision 1.
```

A published revision is immutable. To publish a new version of a flow that already exists, read its current
version with `flow show` and pass it as `--if-match`; see
[Runbook 7](../guides/operations/install-a-flow.md).

One warning is expected with this example unless your org already has a department named `Logistics`: the
loss path of the flow forwards the service to that department, and the publisher warns that it does not
exist yet (`FLX65`). Create the department first to silence it, or accept the warning; the forward effect
only runs if the customer takes the "did not receive it" path. Two other examples ship in the same folder:
`schedule_visit.star` and `triage_support.star`.

## 3. Check what is in force

```bash
poph --config poph.toml --org <org-slug> flow list
poph --config poph.toml --org <org-slug> flow show confirm_delivery
```

`flow list` shows the flow as `active` with its revision in force; `flow show` names the same revision and
prints the draft script. Publishing alone does not give the flow to any agent.

## 4. Release it to the agent

An agent only uses flows released to it:

```bash
poph --config poph.toml --org <org-slug> flow release --flow confirm_delivery <agent-slug>
```

```text
flow `confirm_delivery` released to agent `Bia`.
```

## 5. List the Cases

A flow run inside a conversation is tracked as a Case. Before any conversation uses the flow there are
none:

```bash
poph --config poph.toml --org <org-slug> case list
```

```text
No case matches these filters.
```

## 6. Trigger it in the test chat

Start the server and open the Console as in the quick start, sign in with the global token, open the agent
and its **Test chat** tab; the screen is described in
[Test chat of the agent](../reference/console.md#test-chat-of-the-agent). Send a message that matches the
example's trigger, for example "did my order arrive?", and answer the agent's questions. The first step of
the flow asks for the order number.

This step needs the OpenAI-compatible model endpoint configured in the quick start
([Configuration](../reference/configuration.md) covers the fields and variables). With no endpoint
configured, the server and the Console still run, but the turn cannot produce a reply and the flow does not
start; the test chat reports the turn as unavailable instead of inventing an answer.

After the conversation, `poph --org <org-slug> case list` shows the Case the flow opened, and
`poph --org <org-slug> case show <case id>` shows its executions, steps and answered fields.

## Where next

- Publishing new revisions, formatting and diffing scripts, and diagnosing a flow that does not start:
  [Runbook 7 and 8](../guides/operations/install-a-flow.md).
- What a flow does at runtime, and how Cases and effects behave:
  [Flows and Cases](../concepts/flows-and-cases.md).
- Writing your own script: the [flow language](../reference/flow-language.md).
