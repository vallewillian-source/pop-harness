# Console end-to-end tests

The Console has a manual Playwright suite for the real application: a `poph` binary with the Console
bundle embedded, a temporary harness instance, deterministic local stubs for the model, EvolutionAPI and
the identity service, and a browser driving the four viewport/theme projects. This page is for
contributors who need to run it, read its report or change a spec. It is never part of CI.

`Code:` `scripts/console-e2e.sh`, `console/playwright/playwright.config.ts`, `console/playwright/`.

## What the suite runs

Each run boots one `poph` process from the compiled binary (see `fixtures/global-setup.ts` and
`harness/poph.ts`) with the Console embedded at build time. The instance uses a temporary data directory,
ephemeral loopback ports, the disk media backend, token plus external authentication, `default_locale =
"en-US"` and the assistant enabled. The Console is exercised through the `en-US` translation catalogue by
`fixtures/i18n.ts`; the language-switch case compares against the imported `pt-BR` catalogue, so specs
carry no localized product text.

Around the instance the suite starts:

- an OpenAI-compatible streaming LLM stub (`stubs/llm.ts` and `stubs/llm-rules.ts`) that answers from
  deterministic markers in the prompt, such as `E2E:MARKDOWN`, `E2E:SLOW`, `E2E:FAIL`, `E2E:KB`,
  `E2E:PRODUCT`, `E2E:SEND_FILE`, `E2E:TRANSFER`, `E2E:BOT_READ` and `E2E:BOT_FILL`, and exposes
  `/__e2e/llm/requests` and `/__e2e/llm/reset` for assertions;
- a local EvolutionAPI sink and proxy (`stubs/evolution.ts`) that stores instances, QR states, webhook
  captures and outbound sends, and posts inbound envelopes so no real WhatsApp call is made;
- an Ed25519 identity stub (`stubs/identity.ts`) with a per-run key pair and JWKS file; the fixture
  intercepts the Console's same-origin `/v1/auth/refresh`, `/logout`, `/switch-org` and `/reauthenticate`
  calls per browser context so human sessions carry roles without a running identity service;
- a directory stub (`stubs/directory.ts`) installed per browser context by the fixture:
  `/v1/directory/members`, `/v1/directory/team` and `/v1/directory/invitations` serve two seeded people
  (the signed-in user and the seeded `E2E Member`, or `E2E Owner` when the signed-in user is the member)
  with valid `DirectorySnapshot`/`DirectoryMember`/`DirectoryInvitation` shapes, while departments and
  memberships still come from the real Harness routes;
- a local Web Push subscription sink (`stubs/push.ts`) on an ephemeral `127.0.0.1` port, recorded in
  `run.json` as `push.url`, which counts encrypted `aes128gcm` POSTs per fake endpoint and exposes
  `/__e2e/push/reset`, `/__e2e/push/records` and `/__e2e/push/counts`; every harness boot receives
  disposable per-run VAPID keys (`POPH_VAPID_PRIVATE_KEY`, `POPH_VAPID_PUBLIC_KEY`,
  `POPH_VAPID_SUBJECT` = `mailto:e2e@e2e.invalid`), so `GET /admin/v1/orgs/{org}/push/key` answers
  `enabled: true`; a browser context opened with a `pushEndpoint` option gets a fake P-256 push
  subscription through an init script, and the Console registers it in the real Harness;
- a local runtime bridge (`fixtures/bridge.ts`) that exposes control routes for minting JWTs, sink
  operations and shutdown;
- the real embedding model from the suite's private cache when present, or a model-less mode for the
  isolated harness checks.

The main harness keeps `[auth].pop_auth = false`: the existing specs sign in through `/login/token`, and
the Team screen only renders with `pop_auth = true` and a human session. `specs/channel-owners.spec.ts`
(OWN-01..OWN-10) therefore boots its own isolated harness per worker with `popAuth: true` over the same
run stubs and opens human contexts against it through the shared fixture. The directory routes are also
registered for every `loginAs` context on the main harness, so the people source still resolves there.

The suite lives under `console/playwright/`: `specs/` holds one file per area, `pages/` the page objects,
`fixtures/` the test fixtures and shared helpers, `harness/` the runtime launcher and seed builders,
`stubs/` the local doubles, and `assets/` the binary upload fixtures. The 167 catalog IDs are written in
square brackets at the start of their test titles (for example `[AUTH-01]`), and tests carry tags such as
`@smoke`, `@matrix`, `@whatsapp-sink` and `@human`. `specs/channel-owners.spec.ts` covers OWN-01..OWN-10
(directory stub, member-owned channels, Team actions, notifications and the assistant-channel regression)
across all four projects. `specs/contract.spec.ts` checks the Playwright configuration without a browser;
`specs/foundation.spec.ts`, `specs/harness.spec.ts`, `specs/stub-llm.spec.ts` and
`specs/stub-identity-evolution.spec.ts` prove the platform and stubs.

## Running it

The runner is `scripts/console-e2e.sh` in the `pop-harness` repository. It needs Node 22.18 or newer,
pnpm, `console/node_modules` (`pnpm --dir console install --frozen-lockfile`), a Rust toolchain, and either
the system Chrome (`google-chrome`/`chromium`) or a Playwright-downloaded Chromium when
`POPH_E2E_BROWSER=bundled` is set. The build guard asks for more than 60 GB free on `/`; the run guard
asks for at least 20 GB free on the repository filesystem.

Build the binary and run the suite:

```bash
CARGO_TARGET_DIR="$HOME/.cache/pa-build/console-e2e" bash scripts/console-e2e.sh --build-only
bash scripts/console-e2e.sh --binary <path-printed-by-build-only> --tier full
```

`--build-only` runs `console/scripts/build.sh` (type check plus Vite bundle), then
`cargo build --release --locked -p poph -p poph-files -p poph-plugin-eco --bins`, and copies `poph`,
`poph-extractor` and the example plugin into `$HOME/.cache/pop-harness-console-e2e/bin/<short-sha>/`.
It prints that shared directory and the `sha256` of `poph`. `CARGO_TARGET_DIR` must stay outside the
worktree and outside the local stack cache. `--binary <path>` (or `POPH_E2E_BINARY`) points a run at an
already built binary; the file must be executable.

The options are:

| Option | Effect |
| --- | --- |
| `--tier smoke\|full\|matrix` | Select the tier (default `full`): `smoke` runs `@smoke` in `desktop-light`; `full` runs every spec in all four projects; `matrix` runs `@matrix` in the three matrix projects. |
| `--grep <regex>` | Filter test titles. An explicit `--grep` wins over the tier default; when `POPH_E2E_LLM_URL` is set and no `--grep` was given, only `@llm-agnostic` tests run. |
| `--project <name>` | Run one project: `desktop-light`, `desktop-dark`, `mobile-light` or `mobile-dark`. |
| `--spec <path>` | Restrict to one spec file. |
| `--repeat-each <n>` | Repeat each selected test `n` times. |
| `--workers <n>` | Worker count (default 3; also `POPH_E2E_WORKERS`). |
| `--headed` | Show the browser. |
| `--out <dir>` | Report directory (also `POPH_E2E_OUT`). |
| `--build-only` | Build the binaries and store them in the shared cache, without running tests. |
| `--install-model` | Install the embedding model into the suite cache; needs `--binary` or `POPH_E2E_BINARY`. |
| `--no-build` | Accepted; the runner never builds implicitly during a test run. |
| `--self-check` | Prove CI isolation and typecheck without a browser. |
| `-h`, `--help` | Print the usage text. |

Typical focused commands:

```bash
bash scripts/console-e2e.sh --binary <path> --tier smoke
bash scripts/console-e2e.sh --binary <path> --spec console/playwright/specs/auth.spec.ts
bash scripts/console-e2e.sh --binary <path> --grep 'INB-0[23]' --project desktop-light
bash scripts/console-e2e.sh --binary <path> --tier full --out "$HOME/.cache/pop-harness-console-e2e/runs/check"
bash scripts/console-e2e.sh --self-check
```

The embedding model is required for the knowledge-base and product-search cases. It is cached in
`$HOME/.cache/pop-harness-console-e2e/models` (`POPH_E2E_MODELS_DIR` overrides the directory) with
`model_int8.onnx` and `tokenizer.json`; when the files are absent, run `--install-model` once:

```bash
bash scripts/console-e2e.sh --binary <path> --install-model
```

The install command writes a throwaway `poph.toml` and data directory under `TMPDIR`, runs
`poph model install --json` and removes the throwaway directory. `KB-04` starts a second, isolated harness
without the model to prove the "search not ready" banner. The model cache is separate from the local
stack cache and is never read from it.

### Projects and tiers

`console/playwright/playwright.config.ts` defines four projects:

| Project | Viewport | Color scheme | Tests |
| --- | --- | --- | --- |
| `desktop-light` | 1440×900 | light | Every test in `specs/`. |
| `desktop-dark` | 1440×900 | dark | Only tests matching `@matrix` (project `grep`). |
| `mobile-light` | 390×844, touch and mobile | light | Only tests matching `@matrix`. |
| `mobile-dark` | 390×844, touch and mobile | dark | Only tests matching `@matrix`. |

The matrix sweep (`specs/matrix.spec.ts`, `[SHELL-06]`) visits the main screens and asserts no horizontal
overflow, no `console.error`/`pageerror`, the expected theme attribute and an attached screenshot named
`<project>/<screen>.png`; it also covers the mobile Inbox flow with `InboxMobileBar`. The dark, mobile
projects are selected by `grep` instead of `test.skip`, so a full run has no skipped tests. The default
run keeps `retries: 0`, `fullyParallel: false`, three workers, a 300 s per-test timeout, and retains
trace and video only on failure.

## Environment variables

| Variable | Meaning |
| --- | --- |
| `POPH_E2E_BINARY` | Binary path, same as `--binary`. |
| `POPH_E2E_OUT` | Report directory, same as `--out`; default `$HOME/.cache/pop-harness-console-e2e/runs/<UTC timestamp>`. |
| `POPH_E2E_WORKERS` | Worker count, same as `--workers`; default 3. |
| `POPH_E2E_MODELS_DIR` | Model cache directory; default `$HOME/.cache/pop-harness-console-e2e/models`. |
| `POPH_E2E_BROWSER` | Set to `bundled` to use Playwright's downloaded Chromium instead of `channel: "chrome"`. |
| `POPH_E2E_LLM_URL` | Optional OpenAI-compatible endpoint for a real model; when set, the default filter becomes `@llm-agnostic`. |
| `POPH_E2E_LLM_MODEL` | Model name sent for the external endpoint (default `stub-llm`). |
| `POPH_E2E_LLM_KEY_ENV` | Environment variable name the harness reads the model key from (default `POPH_E2E_LLM_KEY`). It must not collide with a managed variable or use a `POPH_` prefix other than the default. |
| `POPH_E2E_LLM_KEY` | Default key variable name; the harness always receives a disposable per-instance value. |
| `POPH_E2E_INSTALL_MODEL` | Set by `--install-model`; installs the model before running. |
| `POPH_E2E_NO_BUILD` | Set by `--no-build`; records that the run does not build. |
| `POPH_E2E_KEEP` | Set to `1` to keep the temporary instance directory after stop. |
| `CARGO_TARGET_DIR` | Cargo target directory for `--build-only`; must stay outside the worktree and the local stack cache. |

`POPH_E2E_LLM_URL` switches the suite to an external model without starting the local LLM server. The
harness still receives a disposable value in the variable named by `POPH_E2E_LLM_KEY_ENV`, never a real
secret inherited from the parent environment; point the URL at a keyless endpoint or a local proxy that
adds the key. The optional real-model run is limited to tests tagged `@llm-agnostic`.

## Isolation guarantees

The suite never uses the local development stack (`127.0.0.1:18491`, port `8098`, port `8110`, or the
shared `$HOME/.cache/poph-local-stack` directory):

- Every server, LLM stub, Evolution sink and bridge binds an ephemeral free port on `127.0.0.1` chosen by
  `harness/ports.ts`. Forbidden ports (`18491`, `8098`, `8110`) and the legacy proof ports
  (`18795`–`18797`) are rejected by `--binary`, `--out`, `POPH_E2E_OUT`, `POPH_E2E_BINARY`,
  `CARGO_TARGET_DIR`, `POPH_E2E_MODELS_DIR` and `TMPDIR` validation.
- A data directory must be a `mktemp` directory with the `poph-e2e-` prefix under `TMPDIR`; paths under
  the canonical local stack cache are refused for the binary, reports, models, plug-ins, JWKS and data.
- Each harness instance receives fresh disposable values for `POPH_CIPHER_KEY`, `EVOLUTION_API_KEY`,
  `POPH_MEDIA_SIGNING_KEY`, the disposable VAPID key pair (`POPH_VAPID_PRIVATE_KEY`,
  `POPH_VAPID_PUBLIC_KEY`, `POPH_VAPID_SUBJECT`) and the model key variable, and a sanitized environment
  that drops inherited configuration and secrets. Parent `POPH_CONFIG`, `POPH_DATA_DIRECTORY` and
  similarly managed variables never reach the child.
- The harness records a read-only snapshot of `$HOME/.cache/poph-local-stack` and probes
  `http://127.0.0.1:18491/healthz` before and after the run; `isolation.json` in the report directory
  stores the before/after entries, `localStack.unchanged` and the two health probes. The suite never
  writes to the local stack or to that port.
- WhatsApp interactions go to the local Evolution sink through a loopback proxy; the QR image is fixed
  test data and no provider is contacted.
- The temporary SQLite databases (`harness.db`, `rag.db`) and disk media live in the `poph-e2e-*` directory
  and are removed when the instance stops unless `POPH_E2E_KEEP=1`.

## Reports, logs and screenshots

The runner prints the output directory and its HTML and JSON report paths. A report directory contains:

- `playwright-report/index.html` — the Playwright HTML report, opened with `open` in a browser (the runner
  never opens it automatically).
- `results.json` — the Playwright JSON report: `stats` with `expected`, `unexpected`, `flaky`, `skipped`
  and `duration`, and `suites` → `specs` → `tests` with `projectName`, test title, status and per-result
  duration. Test titles carry the `[ID]` tags; count distinct IDs in passed tests to verify catalog
  coverage (74 IDs, with `INB-05a` and `INB-05b` covering `INB-05`).
- `run.json` — run metadata: `baseUrl`, `globalToken` (disposable, per-run), `dataDir`, `logFile`,
  `binary`, `binarySha256`, `harnessSha`, `outDir`, `startedAt`, and the `llm`, `sink`, `identity` and
  `bridgeUrl` endpoints.
- `isolation.json` — the local-stack snapshot comparison and healthz probes described above.
- `harness/poph-<port>.log` — the `poph` log of each instance started by the run, including restarts on a
  new port.
- `test-results/` — failure artifacts: the retained trace, video and screenshot for a failed test.

Matrix screenshots are attached to the report as `<project>/<screen>.png` (`desktop-light/...`,
`desktop-dark/...`, `mobile-light/...`, `mobile-dark/...`). When a test fails, the report keeps its trace
and video under `test-results/`; on a green run that directory only carries the run metadata.

## Why it is not in CI

The suite is a manual tool by decision: it boots the release binary with the embedded Console, requires a
Chromium/Chrome install (and Node dependencies and optionally the 127 MB embedding model), runs for
minutes, and depends on the host's browser and port availability. It deliberately stays out of
`.github/workflows/`, `scripts/ci-fast.sh`, `scripts/ci.sh`, `scripts/ci-changes.sh` and the Console
`test`, `typecheck` and `build` scripts. `bash scripts/console-e2e.sh --self-check` is the guard that
proves this: it greps those CI files for `playwright` and `console-e2e`, confirms `vitest list` contains no
file under `playwright/`, and runs the Playwright TypeScript check (`pnpm --dir console run
e2e:typecheck`) without starting a browser. CI continues to run only the Rust tests, the Console Vitest
component tests and the contract/API checks.

## Limitations

- Human sessions are produced by intercepting the Console's same-origin identity routes in Playwright and
  signing JWTs with the suite's Ed25519 key. This proves the Console's consumption contract, not the
  external identity service. The directory stub answers the Team screen and people source with two
  seeded identities and mutates only its per-context state; it does not contact the identity service.
- The main harness keeps `pop_auth = false`; Team flows run against a per-worker isolated harness with
  `pop_auth = true` and human sessions. On mobile Channels cards the released-channel state renders the
  `No owner` line in the compact card and opens the owner select through `Manage`; OWN-08 asserts the
  chip and `Choose owner` in the desktop projects and the compact line plus the `Manage` drawer in the
  mobile projects.
- Web Push assertions count encrypted POSTs at the local sink and check the `aes128gcm` headers and body
  shape; the sink never decrypts the payload, and the fake browser subscription is installed through a
  Playwright init script rather than a real push service.
- Knowledge-base and product-search tests need the embedding model in the suite cache; only the `KB-04`
  embedded harness intentionally runs without it.
- The optional external LLM mode expects an endpoint reachable at `POPH_E2E_LLM_URL`; the harness sends
  the disposable key value, so real authentication needs a local proxy or a keyless endpoint.
- The suite runs against ephemeral loopback ports and temporary data directories; it is not a replacement
  for the production/monorepo deployment verification.
