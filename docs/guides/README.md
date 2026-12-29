# Guides

How-to pages for operators and integrators: step-by-step work on an installed app and integrations with
external systems.

- [Operations](operations/README.md) — operational runbooks: start and stop, upgrade, backup and restore,
  plugins, Jev gates, cluster, flows and the ARM64 build.
- [Model providers](model-providers.md) — pointing the Harness at an OpenAI-compatible model service and
  proving a new endpoint.
- [WhatsApp through EvolutionAPI](whatsapp-evolution.md) — the EvolutionAPI client, webhook, output and
  the server switch.
- [Channel plugin example](channel-plugin-example.md) — a worked example of a channel plugin and its link
  to the queues.
- [Matrix local environment](matrix-local-environment.md) — an isolated development Synapse loading two
  Application Services at once.
- [Variable documents](variable-documents.md) — marking PDF fields, the Send document element, publication
  freeze, file-or-link delivery, public links, limits and troubleshooting.
- [Console UI modules](console-modules.md) — configuring an external module for the Console shell: the
  manifest, capabilities, mount contract and host states.
- [Desktop app](desktop-app.md) — the Tauri 2 desktop app for the Console: architecture, product
  profiles, local server, install per system, data folders, upgrade from 0.3, release signing, build
  and release, security model, sessions, smoke suite and known gaps.
- [Connecting an MCP client](mcp.md) — enabling the MCP endpoint per organization, MCP keys and
  levels, toolsets and URL filters, client setup (Claude Code, Codex, Cursor/VS Code, Claude
  Desktop, curl), the security model and troubleshooting.
- [POP Harness agent skill](https://github.com/vallewillian-source/pop-harness-skills) (external
  repository) — the official agent skill that lets an AI agent install, configure, troubleshoot and
  operate a self-hosted instance without a source checkout; install it with
  `npx skills add vallewillian-source/pop-harness-skills`. It is an agent-side package, separate from
  installing or running the server.
