# Getting started

The evaluator path through POP Harness, in a few steps: install the server on a Linux machine, install the
desktop app or run it from the terminal, look around the Console, work one small flow end to end, and then read
deeper. It assumes no prior knowledge of the project.

## 0. Install the server on a Linux machine

To run POP Harness on its own server, follow [Install and run the server](server.md): measured requirements,
the Docker Compose path and the Linux systemd package, first access, model configuration, the first answer in
the Console, updates, full-server backup and restore, an SSH tunnel and HTTPS with Caddy.

## 1. Install the desktop app

The fastest path is the [desktop app](desktop.md) for Linux x64, macOS arm64 or Windows x64 (a
Tauri 2 shell). Install it, then choose **Use this computer as the server** to set up a local server
on this computer (the app downloads and manages the server and opens the Console signed in) or
**Connect to an existing server**. Setup asks for an organization name, an optional
OpenAI-compatible model provider and whether to download the search model; no terminal is needed.
Coming from 0.3, uninstall it first: local-server data from 0.3 is not migrated and stays in the old
folders, and remote-server users reconnect once. The page also covers the data and log folders,
backup and restore, switching between local and remote servers, troubleshooting and uninstall.

## 2. Run the quick start from the terminal

Follow the [Quick start](../../README.md#quick-start) in the root README. You will build the binary and the
Console, write a minimal `poph.toml` with the secret variables in the environment only, check that the
server runs without a model key, connect a model endpoint, create the first org and agent, and chat with the
agent from the terminal.

Two things from that page matter for everything after it:

- The model endpoint you configure there is what lets the agent answer. Without it the server starts and the
  Console works, but no chat turn produces a reply.
- The global token printed once by `poph token global` is how you sign in to the Console. Keep it somewhere
  safe; only its hash goes into `poph.toml`.

## 3. Take a short tour of the Console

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

## 4. Run your first flow

Continue to the [first-flow tutorial](first-flow.md). It starts from the state the quick start leaves behind,
validates one of the example flows shipped in `tests/flows/examples/`, publishes it, releases it to the
agent, and triggers it from the test chat.

## 5. Where next

- To install and run the server on Linux with Docker Compose or the systemd package, start at
  [Install and run the server](server.md).
- To install or run the desktop app, start at [the desktop install guide](desktop.md) and the
  [desktop app guide](../guides/desktop-app.md).
- To connect WhatsApp, run beside an existing Evolution API and n8n, or check telemetry and the Evolution
  version, read [WhatsApp and n8n](whatsapp.md).
- To understand how a message becomes a reply, read the [overview](../concepts/overview.md) and then the
  [turn](../concepts/turn.md).
- To operate an installed app, start at the [operational runbooks](../guides/operations/README.md), including
  [upgrading the version](../guides/operations/upgrade.md) and
  [backing up and restoring the whole server](../guides/operations/server-backup.md).
- To have an AI agent install, configure, troubleshoot or operate a self-hosted instance without a source
  checkout, install the [official POP Harness skill](https://github.com/vallewillian-source/pop-harness-skills)
  with `npx skills add vallewillian-source/pop-harness-skills`. It is an agent-side package: the server
  itself still comes from the [server install guide](server.md) or the [desktop app](desktop.md).
- To integrate with the Harness, use the [API](../reference/api.md) and the
  [channel contract](../reference/channel-contract.md); the full map of every page is the
  [documentation cover](../README.md).
