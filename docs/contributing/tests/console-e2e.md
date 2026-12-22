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
  subscription through an init script, and the Console registers it in the real Harness. The same stub
  records whether `Notification.requestPermission` ran synchronously in the click handler (and during
  user activation), counts `subscribe` and `unsubscribe` calls, replaces `Notification` with a page
  recorder, records Web Audio chime starts through a fake `AudioContext`, exposes `navigator.brave`,
  can make `subscribe` reject with an `AbortError`, can remove `PushManager` and the service worker
  registration (`page-only`), can set `isSecureContext` to false and can control `document.hidden`,
  `document.visibilityState` and `document.hasFocus`. `decryptPushPayload` decrypts a captured
  `aes128gcm` record in Node with the subscription private key so a spec can assert the payload
  `kind`, `org_id`, `conversation_id` and `url` (the sink itself never decrypts);
- a local runtime bridge (`fixtures/bridge.ts`) that exposes control routes for minting JWTs, sink
  operations and shutdown;
- the real embedding model from the suite's private cache when present, or a model-less mode for the
  isolated harness checks.

The main harness keeps `[auth].pop_auth = false`: the existing specs sign in through `/login/token`, and
the Team screen only renders with `pop_auth = true` and a human session. `specs/channel-owners.spec.ts`
(OWN-01..OWN-10) therefore boots its own isolated harness per worker with `popAuth: true` over the same
run stubs and opens human contexts against it through the shared fixture. `specs/notifications.spec.ts`
(NOT-01..NOT-10) boots the same isolated harness with `popAuth: true` and a shared push sink, uses a
unique fake endpoint per case, resets the sink for that endpoint before the case and opens human contexts
through `loginAs`. The directory routes are also registered for every `loginAs` context on the main
harness, so the people source still resolves there.

The suite lives under `console/playwright/`: `specs/` holds one file per area, `pages/` the page objects,
`fixtures/` the test fixtures and shared helpers, `harness/` the runtime launcher and seed builders,
`stubs/` the local doubles, and `assets/` the binary upload fixtures. The 178 bracketed IDs are written
in square brackets at the start of their test titles (for example `[AUTH-01]`): the 80 reactivity cases
(`WA`, `HU`, `AI`/`SY`, `IN` and `XS`; see [Reactivity catalog](#reactivity-catalog)), `[RCV-SMOKE]`
and the other 97 tags, including the 10 notification cases (`NOT-01`..`NOT-10`; see
[Notifications catalog](#notifications-catalog)). Tests carry tags such as `@smoke`, `@matrix`, `@slow`,
`@whatsapp-sink`, `@human`, `@reactivity` and `@notifications`. `specs/channel-owners.spec.ts` covers
OWN-01..OWN-10 (directory stub, member-owned channels, Team actions, notifications and the
assistant-channel regression; OWN-04 enables notifications through the compact prompt and confirms the
registration with the server lookup route) across all four projects; `specs/notifications.spec.ts`
holds the notification catalog. `specs/reactivity-*.spec.ts` holds the reactivity catalog.
`specs/personal-lines.spec.ts` covers personal lines inside Internas (`PCH-E2E-02`..`PCH-E2E-06` and the
checkpoint screenshots) in all four projects with Matrix off; its helpers live in
`pages/internal-chat.ts`.
`specs/mcp.spec.ts` (`@mcp`) covers the Company → MCP tab: an admin enables MCP, creates a
read-level key and copies the client snippet; the spec process then performs JSON-RPC
`server/discover`, `tools/list` and read-only `tools/call` against the harness `/mcp` endpoint
with that key, the activity list shows the call, and a read-level (operator) session does not see
the MCP tab. The spec runs in all four projects (`@mcp` tests are selected by the dark and mobile
projects like `@matrix`), keeps the stub LLM/Evolution harness, and never calls a paid model or a
real channel. `scripts/mcp-smoke.sh <base> [token-file]` is the curl-only counterpart for a
running server.
`specs/contract.spec.ts` checks the Playwright configuration without a browser;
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
| `--spec <path>` | Restrict to one spec file. With `--project`, pair it with `--grep` because Playwright 1.64 consumes the positional spec; see [Reactivity catalog](#reactivity-catalog). |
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

## Reactivity catalog

The reactivity suite proves that conversation changes reach every authorized viewer live, without a
reload. Its 83 tests all carry `@reactivity`: the 82 cases are grouped by spec file below, and
`specs/reactivity-smoke.spec.ts` (`[RCV-SMOKE]`) proves the tooling (the world boots, an inbound
message reaches A's list live and the recorder captures `message.created`):

| Spec | Cases | Focus |
| --- | --- | --- |
| `specs/reactivity-whatsapp.spec.ts` | WA-01..WA-20 | WhatsApp inbound text, media, reactions, echo, connection, avatar, member lines, via number and phone (`device`) messages |
| `specs/reactivity-operator.spec.ts` | HU-01..HU-17 | Operator reply, takeover, handback, assignment, transfer, close/reopen, read and reaction actions |
| `specs/reactivity-ai-system.spec.ts` | AI-01..AI-08, SY-01..SY-11 | Assistant reply, typing, failure, transfer, summary, file reply and system changes |
| `specs/reactivity-internal.spec.ts` | IN-01..IN-10 | Internal conversations, groups, membership changes, read state and visibility |
| `specs/reactivity-cross.spec.ts` | XS-01..XS-16 | Multi-tab streams, replay, filters, paging, org isolation, visibility loss, convergence and clock ticks |

`SY-01` also carries `@slow` (it boots its own isolated harness with auto-close enabled), and
`XS-13` also carries `@matrix`; no reactivity test is tagged `@smoke`.

### World

Each test starts a fresh `ReactivityWorld` from `harness/reactivity-seed.ts` against the run's real
harness, with a unique suffix per world:

- **Organizations and departments:** org X and org Y; org X holds departments D1 and D2. D1 has
  members A and B; D2 has member C.
- **Actors:** M is a manager in org X; A, B and C are operators in org X (A and B in D1, C in D2); Z
  is an operator in org Y and also a member of org X. `fixtures/reactivity.ts` authenticates each
  actor through the identity stub and opens one `BrowserContext` and page per actor (A, B, C, M, Z),
  each with `ui` (`pages/reactivity.ts` locators), `api` (bound actions) and `createRecorder()`;
  `newContext()` opens another tab or context for the same actor.
- **Numbers and assistant:** W1 (`5511999000001`) is a D1 line connected to the seeded assistant
  `G Assistant <suffix>` (department D1, handoff department D2); W2 (`5511999000002`) is an
  organization line in D1 without an assistant; W3 (`5511999000003`) is an organization line without a
  department or assistant, owned by A. Twelve `Contact cN` contacts are seeded; `contact`, `addContact`
  and `ensureContacts` extend them.
- **Helpers:** `inbound(line, contact, payload)` posts text, image, document or reaction payloads
  through the Evolution sink bridge (`fromMe` for device echoes, `pushName`, ids and timestamps);
  `connectionUpdate(line, state)` posts a connection state; `profilePictureUrl(name)` and
  `setProfilePicture(contact, url)` serve and point contact avatar URLs through the sink;
  `seedConversations`, `findConversation`, `enableMatrix`, `tokenFor` and `mintToken` complete the
  fixtures. `world.actions` (and each actor's `api`) drives assume, handback, assign, transfer, close,
  reopen, read, reply, react, the internal create/post/add/remove/leave/read calls and the
  conversation and message queries as the given actor.

### Recorder and failure classes

`harness/sse-recorder.ts` opens a Node SSE client per actor to `GET /admin/v1/orgs/{org}/events` with
the actor's token, an optional `after` cursor and `Last-Event-ID` on reconnect, and records each frame
as `{seq, kind, conversation_id, payload, created_at}`. `waitFor(kind, predicate, timeoutMs)` resolves
the first matching event and `noEvent(predicate, windowMs, {sinceSeq})` fails when a matching event
arrives; `mark()`, `eventsSince(seq)`, `eventsOfKind(kind)` and `lastEventId` inspect the capture.
Timeouts list the last captured `seq:kind` entries. The recorder splits server-side from Console-side
failures:

- **S** — the server writes no event or an incomplete one; the recorder never sees the expected event.
- **V** — the visibility filter hides the event from a viewer that should receive it; the rightful
  viewer's recorder misses it, or an unauthorized viewer receives it.
- **C** — the recorder sees the event but the Console has no handler for it or refetches the wrong
  data.
- **R** — race or stale request state: the event arrives, but an in-flight response overwrites newer
  state or a refresh loses loaded state.
- **F** — fan-out or connection starvation: multiple streams or blocked streams leave a tab stale, for
  example a second tab starves while more than one `/events` request runs per tab.
- **T** — a time-based element with no ticker: waiting minutes or relative times stay frozen between
  events.

### Running a reactivity group

Build the binary first with `--build-only` (see [Running it](#running-it)); it stores `poph` under
`$HOME/.cache/pop-harness-console-e2e/bin/<short-sha>/`, where `<short-sha>` is the short HEAD SHA of
the checkout. The Console bundle is embedded at build time, so rebuild after changing Console code.

Run one group in `desktop-light` with one worker:

```bash
bash scripts/console-e2e.sh \
  --binary "$HOME/.cache/pop-harness-console-e2e/bin/<short-sha>/poph" \
  --project desktop-light \
  --grep "@reactivity" \
  --spec console/playwright/specs/reactivity-whatsapp.spec.ts \
  --workers 1
```

Pass `--grep "@reactivity"` together with `--spec`: Playwright 1.64 treats the positional spec after
`--project` as consumed (the runner forwards `--spec` as a positional argument), so the grep keeps the
selection. The full reactivity suite is `--grep "@reactivity"` without `--spec`:

```bash
bash scripts/console-e2e.sh --binary "$HOME/.cache/pop-harness-console-e2e/bin/<short-sha>/poph" --grep "@reactivity"
```

With the default `full` tier and no `--project`, all 82 cases and `[RCV-SMOKE]` run in `desktop-light`;
the three matrix projects run only `XS-13` (the single `@matrix` case). `--tier smoke` never selects a
reactivity test.

### Skips and residuals

- `WA-12` is skipped under the PRD §10 fallback: the E2E sink's URL is rejected by the avatar download
  policy (https-only, no IP literal, no explicit port). Server test
  `crates/poph-server/tests/conversation_avatars.rs` and Console component tests
  `console/src/screens/inbox/InboxList.test.tsx` and `ConversationView.test.tsx` cover
  `conversation.avatar` at the list row (A7) and header (B5); the panel (C1) shows the owner/assistant
  avatar.
- `AI-05` is skipped: the LLM stub exposes no marker for the agent's closing tool and the harness boots
  with `[flows] active=false`, so there is no flow close fixture.
- `AI-08` is skipped: there is no flow fixture in the E2E tooling and the harness boots with
  `[flows] active=false`.
- `SY-09` is the P3 residual marked `test.fail()` (`H11`, assistant rename writes no event): renaming
  the assistant does not update the row owner name or the header agent name live. As an expected
  failure it passes the suite while it fails; remove the marker when the event lands.

A `desktop-light` run with `--grep "@reactivity"` therefore has 3 skipped cases, 1 expected failure and
79 passing tests (the 78 remaining cases plus `[RCV-SMOKE]`).

### Cases

#### WA — WhatsApp inbound

| ID | Case |
| --- | --- |
| WA-01 | Inbound text from a new contact appears live in the list, counters and Shell. |
| WA-02 | Inbound to an existing AI conversation moves it to the top and raises unread. |
| WA-03 | Inbound to an open conversation auto-reads without adding unread. |
| WA-04 | Inbound image shows the thumbnail, the panel attachment and the list preview. |
| WA-05 | Inbound PDF shows the document bubble with download and the panel attachment. |
| WA-06 | Inbound reaction on an outbound message adds the reaction chip. |
| WA-07 | Inbound reaction removal clears the reaction chip. |
| WA-08 | Inbound reaction on a conversation not open yet is present when it opens. |
| WA-09 | Inbound text to a closed conversation reopens it live across list, view and panel. |
| WA-10 | Inbound text to a closed assistant-less conversation reopens it to the last assignee. |
| WA-11 | Inbound `pushName` change updates the row, header and panel contact live. |
| WA-12 | Contact avatar change updates the row, header and panel live (skipped; see above). |
| WA-13 | Device echo on a member line appends the outbound bubble and preview without unread. |
| WA-14 | Connection update changes no inbox element; a reaction shows the disconnected error. |
| WA-15 | Burst of inbound texts renders every bubble in order and counts unread. |
| WA-16 | Operator outside the department receives no event and no row for an inbound conversation. |
| WA-17 | Inbound on a member-owned line appears in the owner's Comigo list, count and title only for the owner. |
| WA-18 | Inbound on the second number shows the via-number badge and the panel contact number. |
| WA-19 | Phone message (`fromMe`, Matrix off via `@matrix-off`) on a company AI line shows one device bubble (`conversation.authorDevice`) and preview without unread, the phone-paused strip state (`conversation.stripDeviceTitle`) with take over and hand back; the next customer message gets no AI reply and the strip returns to the queue state, and hand back makes the AI answer again. |
| WA-20 | Phone message on a personal line (Matrix off via `@matrix-off`) shows the device bubble and last-message payload without unread and no hand back. |

#### HU — Operator actions

| ID | Case |
| --- | --- |
| HU-01 | Operator reply stays one bubble and switches the peer view to human handling. |
| HU-02 | Operator image attachment appears live in the peer view and panel attachments. |
| HU-03 | Operator sends to a closed conversation and reopens it live for peer and manager. |
| HU-04 | Operator takeover updates peer list, view, panel and the operator's other context. |
| HU-05 | Operator hands back to AI and the peer list, view and panel revert live. |
| HU-06 | Manager assigns an unassigned conversation to an operator and both sides update live. |
| HU-07 | Manager releases an assigned conversation back to the queue live. |
| HU-08 | Manager transfers an assigned conversation to another department and every viewer updates live. |
| HU-09 | Manager transfers an unassigned AI conversation to another department via UI and API. |
| HU-10 | Operator closes an open conversation and closure reaches peer view, panel and manager list. |
| HU-11 | Operator reopens a closed conversation and the peer view becomes interactive live. |
| HU-12 | Mark as read clears the operator unread badge and Shell counter without touching the peer. |
| HU-13 | Opening a conversation with unread messages clears the other context and Shell live. |
| HU-14 | Operator reaction appears on the peer view and reaches the channel sink. |
| HU-15 | Operator removes the reaction and the peer view loses the chip live. |
| HU-16 | Concurrent takeovers converge both views on the winner without a stale takeover button. |
| HU-17 | Peer view shows the live close and survives a stale close confirmation. |

#### AI and SY — Assistant and system changes

| ID | Case |
| --- | --- |
| AI-01 | Inbound to W1 makes the stub assistant reply live in the view and list preview without unread from the outbound message. |
| AI-02 | Slow reply streams in the view and shows the list typing chip during the turn. |
| AI-03 | Failed AI turn clears view and list indicators without stuck typing. |
| AI-04 | AI transfer moves the row to the target department queue and updates the open view and panel. |
| AI-05 | Agent closes the conversation through the closing tool or flow close path (skipped; see above). |
| AI-06 | Summary update refreshes the panel context and the list preview fallback live. |
| AI-07 | Agent file reply appears as an agent bubble with the file and in the panel attachments. |
| AI-08 | Flow node transfers the conversation to the target department (skipped; see above). |
| SY-01 | Auto-close in a dedicated instance closes the conversation and moves the row to Closed (`@slow`). |
| SY-02 | Inbound reopens an auto-closed conversation live in the list and view. |
| SY-03 | Assistant avatar change updates the list row owner, header, agent bubbles and panel owner card. |
| SY-04 | Re-pointing W1 to another assistant updates rows, header and panel owner card live. |
| SY-05 | Owner change keeps assigned conversations with A and moves an unassigned one to B with privacy. |
| SY-06 | Offboarding B while owning a conversation moves it to the D1 queue for A. |
| SY-07 | New department D3 appears in the open panel select and transfer shows it in header and row. |
| SY-08 | New number W4 connected while the inbox is open shows its via-number badge on inbound. |
| SY-09 | Assistant rename updates the row owner name and header agent name live (expected failure, P3 residual). |
| SY-10 | Waiting minutes increase when the browser clock advances with no events. |
| SY-11 | Relative time changes when the browser clock advances after a new message. |

#### IN — Internal conversations

| ID | Case |
| --- | --- |
| IN-01 | A creates a direct internal conversation and B's internal list shows it live. |
| IN-02 | A posts an internal message and M's list and B's open view update live. |
| IN-03 | A posts an internal file and B's open view shows the file bubble live. |
| IN-04 | B reads an internal conversation and B's other list clears unread while A stays unchanged. |
| IN-05 | A creates an internal group and both B and C see it live. |
| IN-06 | A adds M to the internal group and M's list and B's view update live. |
| IN-07 | A removes C from the internal group and C loses the conversation live while B sees the system line. |
| IN-08 | B leaves the internal group and B's other list drops it live while A sees the system line. |
| IN-09 | Internal group messages stay invisible to C in the event stream and the list. |
| IN-10 | Internal message to A leaves A's external counters and external list unchanged. |

#### XS — Cross-cutting scenarios

| ID | Case |
| --- | --- |
| XS-01 | Two tabs in one context keep one event stream per tab and update live. |
| XS-02 | Three tabs in one context stay live and API calls complete under 2 s. |
| XS-03 | A fresh inbox does not replay old events, refetch twice or inflate unread badges. |
| XS-04 | Reconnect after a dropped event stream replays missed messages once. |
| XS-05 | An event for another conversation leaves the open timeline untouched. |
| XS-06 | A filtered list keeps matching the filter while rows update live. |
| XS-07 | Changing the filter during an in-flight refresh ends on the new filter. |
| XS-08 | Refreshing a loaded page two keeps page-2 rows and moves the updated row to top. |
| XS-09 | Organizations keep their events and list isolated across an org switch. |
| XS-10 | Losing a conversation by transfer reaches the previous holder and closes the open view. |
| XS-11 | A transfer into a department reaches that department's queue live. |
| XS-12 | Messages, image, reaction and status change are all present when opening from another screen. |
| XS-13 | Mobile list and conversation update live in both directions (`@matrix`). |
| XS-14 | Every Shell and list counter converges to the server after a scripted sequence. |
| XS-15 | A hidden tab updates the title count and stays current on return without reload. |
| XS-16 | An idle stream beyond keep-alive still delivers the next event without reconnect storm. |

## Notifications catalog

`specs/notifications.spec.ts` proves the Console notification flow end to end on its isolated `popAuth: true`
harness with the local push sink, and on the isolated harness only. All 10 cases carry `@notifications` and
are written as `[NOT-01]`..`[NOT-10]` at the start of the title. Each case creates its own organization,
uses a unique fake endpoint and resets that endpoint in the sink before running, so the cases do not share
server rows or push deliveries. The spec derives its expected texts from the Console translation catalogue
through `fixtures/i18n.ts` and never repeats localized product text. The push stub records the permission
request inside the click gesture, models Brave `AbortError` and insecure/page-only contexts, records
`Notification` construction and Web Audio chimes, and controls `document.hidden`/focus; the sink decrypts
the captured `aes128gcm` body when a case needs the payload `kind`, `org_id`, `conversation_id` or `url`.

| ID | Case |
| --- | --- |
| NOT-01 | The compact prompt appears on the Inbox (desktop card at most 320 px wide and mobile strip at most 56 px tall); **Enable** calls `Notification.requestPermission` synchronously in the click gesture, subscribes once and registers the endpoint at the server (`lookup.registered: true`). |
| NOT-02 | The settings dialog reports the active state; **Send test notification** reaches the push sink once with `kind: "test"` and shows the success feedback. |
| NOT-03 | With the page hidden, an inbound message for the actor produces exactly one encrypted Web Push at the sink (`kind: "message.created"` with the direct conversation url, no private text) and no page `Notification` or service-worker notification; the chime still plays. |
| NOT-04 | In page-only mode (no `PushManager`, no registration), an inbound message while hidden shows exactly one stubbed `Notification` with the localized title and body and plays the chime; while focused, only the chime plays and the notification count does not grow. |
| NOT-05 | With `navigator.brave` present and `subscribe` rejecting with `AbortError`, the prompt hides, no subscription stays active and the dialog shows "On while the Console is open" with the Brave push setting guidance and the page-only guidance. |
| NOT-06 | With permission denied, the Inbox shows no prompt, the dialog shows the blocked state, the Chrome permission guidance and a disabled device switch. |
| NOT-07 | Turning the device switch off removes only the calling actor's subscription row in this organization (another organization's row for the same endpoint stays) and never calls `unsubscribe()` on the browser subscription. |
| NOT-08 | Signing out removes the actor's subscription row through the standalone removal route without unsubscribing the browser; another actor signing in on the same endpoint finds no registration and performs no `subscribe`. |
| NOT-09 | A non-target operator on another actor's member line receives `{notify: false}` from the decision route for the real event sequence and an unknown sequence, while the target receives `notify: true`; the operator's page shows no `Notification` and plays no chime. |
| NOT-10 | With `isSecureContext` false, the Inbox shows no prompt and the dialog shows the insecure-address state, the secure-address guidance and a disabled device switch. |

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
  duration. Test titles carry the `[ID]` tags; count distinct bracketed IDs in the results to verify
  catalog coverage (178 IDs today: 80 reactivity cases, `[RCV-SMOKE]` and 97 other tags, with
  `INB-05a` and `INB-05b` covering `INB-05`). Case titles in `specs/notifications.spec.ts` also carry
  the `@notifications` tag and are selected with `--grep '@notifications'`.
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
  Playwright init script rather than a real push service. The notifications spec decrypts a captured
  body in the test process with the subscription private key to check the payload fields, and simulates
  browser differences (permission gesture, Brave `AbortError`, page-only, insecure context, visibility
  and focus) through the same init script and `Notification`/`AudioContext` recorders rather than real
  browser builds, so the browser/platform matrix in `docs/guides/notifications.md` remains the manual
  proof for Chrome, Firefox, Zen, Brave, Safari and the desktop apps.
- Knowledge-base and product-search tests need the embedding model in the suite cache; only the `KB-04`
  embedded harness intentionally runs without it.
- The optional external LLM mode expects an endpoint reachable at `POPH_E2E_LLM_URL`; the harness sends
  the disposable key value, so real authentication needs a local proxy or a keyless endpoint.
- The suite runs against ephemeral loopback ports and temporary data directories; it is not a replacement
  for the production/monorepo deployment verification.
