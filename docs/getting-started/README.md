# Getting started

The evaluator path through POP Harness, in four steps: run it locally, look around the Console, work one
small flow end to end, and then read deeper. It assumes no prior knowledge of the project.

## 1. Run the quick start

Follow the [Quick start](../../README.md#quick-start) in the root README. You will build the binary, write a
minimal `poph.toml`, set the secret variables in the environment only, create the first org and agent, and
chat with the agent from the terminal.

Two things from that page matter for everything after it:

- The model endpoint you configure there is what lets the agent answer. Without it the server starts and the
  Console works, but no chat turn produces a reply.
- The global token printed once by `poph token global` is how you sign in to the Console. Keep it somewhere
  safe; only its hash goes into `poph.toml`.

## 2. Take a short tour of the Console

Start the server with `poph --config poph.toml serve` and open the Console at the address from the quick
start. The screens worth a first look, each documented screen by screen in
[Console](../reference/console.md):

- [Organisations](../reference/console.md#organisations-create-edit-and-delete) — each org is an isolated
  tenant with its own agents, departments and tokens.
- [Agents and the Instructions tab](../reference/console.md#agents-and-the-instructions-tab) — the agent the
  quick start created, and the prompt it answers from.
- [Knowledge base of the agent](../reference/console.md#knowledge-base-of-the-agent) and
  [Product catalogue](../reference/console.md#product-catalogue) — what the agent looks up before answering,
  instead of answering from memory.
- [Model and Jev of the agent](../reference/console.md#model-and-jev-of-the-agent) — the model endpoint and
  the fast-decision settings for that agent.
- [Test chat of the agent](../reference/console.md#test-chat-of-the-agent) — a conversation with the agent
  through the same turn WhatsApp uses, without WhatsApp.

## 3. Run your first flow

Continue to the [first-flow tutorial](first-flow.md). It starts from the state the quick start leaves behind,
validates one of the example flows shipped in `tests/flows/examples/`, publishes it, releases it to the
agent, and triggers it from the test chat.

## 4. Where next

- To understand how a message becomes a reply, read the [overview](../concepts/overview.md) and then the
  [turn](../concepts/turn.md).
- To operate an installed app, start at the [operational runbooks](../guides/operations/README.md).
- To integrate with the Harness, use the [API](../reference/api.md) and the
  [channel contract](../reference/channel-contract.md); the full map of every page is the
  [documentation cover](../README.md).
