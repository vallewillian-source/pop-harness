# Roadmap

This file says what the project prioritises and what is out of scope. It changes with the maintainers'
decisions and is not a promise of dates. To propose something, open a proposal issue.

## In development (status as of 2026-12-25)

These items have a settled design and appear in the README as part of the product. The open ones are not in
the binary yet; the landed ones stay listed with `[x]` until this section is pruned:

- [x] **Install without compiling.** The container image `ghcr.io/vallewillian-source/pop-harness` is built for
      `linux/amd64` and `linux/arm64` with `deploy/compose.yaml`, and Linux packages
      `pop-harness-server-<version>-linux-{x64,arm64}.tar.gz` include `poph.service` (managed mode), checksums
      and GPG signatures. Steps, requirements and expected output: [`docs/getting-started/server.md`](docs/getting-started/server.md).
      The workflows are `.github/workflows/server-image.yml` and `.github/workflows/server-package.yml`;
      publication happens with the release.
- [x] **First access and first answer in the Console.** Managed startup writes the first administrator token to
      `first-admin-token` (mode 0600), the Console accepts it, **Connect a model** configures the model in the
      browser with a test and in-process reload, and the assistant answers in its Test tab; `.env`/`poph.toml`
      remains a fallback. See [`docs/getting-started/server.md`](docs/getting-started/server.md#first-answer-in-the-console).
- [x] **WhatsApp with a real number.** Proven in production through the standard stack since 2026-12-21. The
      guide covers the package and coexistence with n8n: [`docs/getting-started/whatsapp.md`](docs/getting-started/whatsapp.md);
      the client contract and the optional `websocket` inbound mode are in
      [`docs/guides/whatsapp-evolution.md`](docs/guides/whatsapp-evolution.md). Real QR pairing with the new
      package path is still to be verified (see the README limitations).
- [x] **Model providers measured.** OpenRouter `deepseek/deepseek-v4.1-flash-1214` passed 18/18 answers and
      tool calls; local `qwen3.5:2b` passed 13/18 answers (18/18 tool calls) and `qwen3.5:0.8b` 10/18 (14/18
      tool calls), so the Ollama `local-model` profile stays experimental. Tables, method and limits:
      [`docs/guides/model-providers.md`](docs/guides/model-providers.md).
- [x] **Data egress documented.** [`docs/concepts/data-egress.md`](docs/concepts/data-egress.md) lists every
      destination, what goes there, when and how to turn it off.
- [x] **Server operations.** Upgrade and rollback for Docker and the Linux package:
      [`docs/guides/operations/upgrade.md`](docs/guides/operations/upgrade.md); full-server backup and restore:
      [`docs/guides/operations/server-backup.md`](docs/guides/operations/server-backup.md).
- [x] **Server image and Linux packages for x64 and ARM64.** Built by workflows with checksums and GPG
      signatures; the ARM64 package needs Ubuntu 24.04 or newer (glibc 2.39+).
- [x] **Flows:** `poph flow` (validate, publish, list, show, diff, format, release), effects, revisions, the
      `fluxo_iniciar` tool and the G9 gate. The language is in [`docs/reference/flow-language.md`](docs/reference/flow-language.md).
- [x] **Cases:** a Case is created for each conversation and closed with it; `poph case` lists and shows a
      case with its flow executions, steps and answered fields.
- [x] **Matrix, phase 2:** images and files in both directions, messages from the device, and expiry.
- [x] **Matrix, phase 3:** several instances on the same Synapse.
- [ ] **Console:** Flows and Cases screens (`poph flow` and `poph case` cover Flows and Cases from the
      terminal).
- [x] **Browser first-run setup:** **Connect a model** in the Console (address, model and key with a
      tool-calling test) saves in managed mode and reloads the server without a terminal restart, with
      read-only fields from `poph.toml`/environment and explicit applying/reverted/unreachable states; on a new
      server, **Try the example company** opens the agent's Test tab with three suggested questions and
      **Start from scratch** keeps the current flow. See
      [`docs/getting-started/server.md`](docs/getting-started/server.md#configure-the-model).
- [x] **Console outside the monorepo:** the design-system package installs from the public npm registry.

## Before `1.0`

What is missing for the project to be recommendable for production by anyone:

- [ ] **Full load test.** 10,000 idle agents and 500 active conversations, on x86_64 and ARM64, with a
      published "target × measured" table. Today the targets are fixed ([`docs/project/decisions.md`](docs/project/decisions.md), D-07)
      and there are only partial measurements ([`docs/project/measurements/server-footprint.md`](docs/project/measurements/server-footprint.md),
      [`matrix-memory.md`](docs/project/measurements/matrix-memory.md)).
- [x] **Public benchmark against Dify and Typebot.** [`bench/report/REPORT.md`](bench/report/REPORT.md) ran the
      same 30 cases three times on each harness with the same model and a fixed business API: POP Harness
      median resolution 56.7% against 76.7% (Dify) and 63.3% (Typebot), time per resolved conversation 19.7 s
      against 11.3 s and 8.1 s, tokens per resolved 7,048.7 against 7,250.1 and 6,098.5. The 60% resolution
      gate failed and the 150-case full round did not run; data, method and reproduction scripts are in
      [`bench/`](bench/report/README.md).
- [x] **Generic model provider.** The `openai_compativel` provider is documented and measured against
      OpenRouter, and Ollama is measured as an experimental local path; see
      [`docs/guides/model-providers.md`](docs/guides/model-providers.md).
- [ ] **Swappable Jev decision.** Today the Jev is an optional third-party service. Allow another decision
      service behind the same interface, with the same principle (the service chooses, the code validates).
- [ ] **External plugin as a channel in the server.** Wire the contract and the supervisor, which are
      ready, to message receiving and sending in `poph serve`.
- [ ] **Search parity measured with a real agent**, not just a synthetic corpus, and calibration of the
      default relevance cut-off.
- [ ] **Clean-machine rehearsal** of the public guide on x64 and ARM64, including real QR pairing with the Linux
      package (in progress).
- [ ] **Built-in person accounts in the Console** (beyond the external identity mode), and a per-token rate
      limit.

## Later

Ideas that fit the project, in no order and with no date:

- Retention policy for Cases.
- Visual flow editor in the Console (the script format was designed so it can edit without losing anything).
- Video transcription (inbound audio transcription exists when `[transcription]` is configured).
- WASM plugins.
- New channels as plugins: email and a website widget.

## Out of scope

Things we decided **not** to do, so nobody spends time on them:

- A generic agent framework. Harness is a customer-service engine, not an orchestration library.
- Redis, Postgres or any other mandatory service. The installation stays a binary and files.
- Intent-routing rules in the core (handoff goes to a department).
- Compatibility with the flow-editor JSON of other products.
