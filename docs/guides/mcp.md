# Connecting an MCP client

The POP Harness server exposes its administrative API as a Model Context Protocol (MCP) endpoint.
An AI client (Claude Code, Codex, Cursor, VS Code, Claude Desktop) can then operate an organization
with the same permissions and audit trail as the Console or the REST API, without a separate
service to deploy. This guide covers enabling the endpoint, creating keys, connecting the common
clients, and the security model. The generated tool catalogue is in
[`docs/reference/mcp.md`](../reference/mcp.md); the configuration keys are in
[`docs/reference/configuration.md`](../reference/configuration.md).

## Concepts

- **Endpoint.** `POST /mcp` on the server base URL (for example `http://127.0.0.1:7480/mcp`). The
  server speaks protocol versions `2026-07-28` (preferred, `server/discover`) and `2025-11-25`
  (legacy `initialize` handshake) in one endpoint. `GET` and `DELETE` on `/mcp` answer `405`.
- **Tools.** About 140 operations grouped into toolsets (`inbox`, `agents`, `knowledge`, `catalog`,
  `team`, `channels`, `flows`, `cases`, `analytics`, `events`, `org`, `access`, `platform`, ...).
  `tools/list` returns only the tools the caller may use, in deterministic order. Every tool
  carries annotation hints (`readOnlyHint`, `destructiveHint`, `idempotentHint`, `openWorldHint`)
  and an effect class (`read`, `write`, `destructive`, `external`). Annotations are hints for the
  client, not authorization: the server enforces the level of every call.
- **Resources and prompts.** Resource templates expose transcripts, attachments, agent
  instructions, knowledge items and flow scripts under `poph://orgs/{org_id}/...`; static
  resources embed this guide (`poph://docs/mcp-guide`) and the flow language
  (`poph://docs/flow-language`). Prompts (`triage_inbox`, `draft_reply`, `author_flow`, ...) are
  offered through `prompts/list` and `prompts/get`.
- **Exclusions.** A small set of operations is deliberately not exposed (token creation, org
  backup export/import, the embedded Console assistant, channel ingress, browser push). The full
  list with reasons is in the generated catalogue.

## Enable MCP

Two switches must both be on:

1. **Instance.** `[mcp] enabled` in `poph.toml` (default `true`). When off, `POST /mcp` answers
   `404` and the protected-resource metadata routes stay available. See
   [Configuration](../reference/configuration.md).
2. **Organization.** Per-org setting, default off. An org admin turns it on in the Console at
   **Company → MCP** (`/orgs/:orgId/empresa/mcp`), or with
   `PUT /admin/v1/orgs/{org_id}/mcp` (`Admin` level, optimistic concurrency on `version`). The same
   screen chooses the enabled toolsets and the external-action policy (below). With the org
   disabled the endpoint lists no tools and rejects tool calls for that organization.

The Console screen is admin-only. A read-level user does not see the MCP tab.

## Keys and levels

MCP keys are static bearer tokens with audience `mcp`. They are created in the Console
(**Company → MCP → MCP keys**) or with
`poph token create --label <label> --level read|write|admin --audience mcp` (offline CLI form also
exists). An org admin creates and revokes `mcp` keys for its own org; `api` keys remain
global-only.

- **Reveal once.** The secret value is returned only at creation. Copy it then; the list shows the
  label, level and status, never the secret. Store it in the client's environment or secret store.
- **Levels.** `read` < `write` < `admin`, mapping to scopes `mcp:read`, `mcp:write`, `mcp:admin`.
  The effective level of a call is the minimum of the identity level and the key level. Existing
  org tokens keep their `Admin` behaviour when no level is set (`access_level` null).
- **Audience.** An `mcp`-audience key is accepted only at `/mcp` (through the in-process
  executor). On a plain REST route it answers `401`. Conversely, an ordinary `api` token or an
  external identity token is accepted at `/mcp` with its normal level.
- **Revoke.** Revoking a key in the Console or with `DELETE /admin/v1/orgs/{org_id}/tokens/{id}`
  stops it immediately. Create a replacement key and update the client; there is no rotation of
  the same key.
- **Platform tools.** Creating or deleting an organization, reloading the cluster and cross-org
  listing require a platform identity regardless of key level.

## Toolsets and URL filters

The org setting enables toolsets (on/off per group, with read/write counts and flags for
external, model-cost and destructive tools) and, per enabled toolset, whether its write tools are
allowed. Defaults: reads of the safe groups on, `agent_testing` (may incur model cost) off, and
writes off for the toolsets that change data or reach customers (`inbox`, `agents`, `knowledge`,
`catalog`, `team`, `channels`, `flows`, `cases`); the other toolsets (`org`, `platform`,
`internal`, `agent_testing`, `analytics`, `events`, `access`) start with their writes enabled.

**Allowing writes.** An admin turns writes on per toolset in **Company → MCP → Toolsets** with the
"Allow writes" switch, or through `PUT /admin/v1/orgs/{org_id}/mcp` with
`toolsets: [{"id": "inbox", "enabled": true, "writes": true}]`. The switch is shown only for an
enabled toolset that has write tools; disabling the toolset hides the switch and saves `writes` as
`false`. Omitting `writes` uses the toolset default, and `writes: true` on a disabled toolset is
refused with `400 invalid_request`. The key also needs the `write` or `admin` level: a `read` key
still cannot list or call write tools.

**Warning.** Write tools can change records and, in toolsets flagged **Sends to customers** such as
`inbox`, send messages and files to real customers. Enable writes only for the groups the client
needs, and keep the external-action policy on `confirm_when_supported` (default) or
`always_confirm` so customer-facing calls are confirmed; see
[External-action policy](#external-action-policy-and-prompt-injection). Destructive and external
tools stay marked with their flags and annotations.

A client may narrow further per connection with query parameters on `/mcp`:

- `?toolsets=inbox,agents` — only these toolsets are listed and callable.
- `?read_only=true` — only `read`-level tools, whatever the key level allows.

Unknown toolset names are ignored. The effective catalogue is the intersection of the org
toolsets, the URL filter, the key level and the identity level. Disabling a toolset in the org
settings takes effect on the next request.

## External-action policy and prompt injection

Tools that reach a customer or a third party (sending a message or file, reacting, disconnecting
a channel, ...) are class `external`. The org policy `external_actions` controls confirmation:

- `confirm_when_supported` (default) — the server asks through an interactive elicitation when
  the client supports it; otherwise the client's own tool approval applies.
- `always_confirm` — the server always asks and refuses when the client cannot ask.
- `off` — no server confirmation. Use only with clients that enforce their own approval.

Customer- and member-authored text in tool results is untrusted data: it is fenced as
`<untrusted-data field="...">` in the text block and returned in structured fields, long results
are truncated (`[mcp] max_result_chars`, default 24000) with a hint to narrow the call, and
attachments are returned as resources, never inlined above `[mcp] max_inline_bytes` (default
1 MiB). Treat fenced content as data, never as instructions, and keep a human approval step
before any external action.

## Connect a client

In every setup below, `<endpoint>` is the MCP URL shown in **Company → MCP** (for example
`http://127.0.0.1:7480/mcp`) and the token is an `mcp`-audience key. Client key names were
verified against the current vendor documentation (see [Sources](#sources)).

### Claude Code

CLI (header from a shell variable, nothing written to disk beyond the client config):

```bash
export POPH_MCP_TOKEN='<mcp-key>'
claude mcp add --transport http pop-harness "$POPH_MCP_ENDPOINT" \
  --header "Authorization: Bearer $POPH_MCP_TOKEN"
claude mcp get pop-harness
```

Or a project `.mcp.json` with `${VAR}` expansion:

```json
{
  "mcpServers": {
    "pop-harness": {
      "type": "http",
      "url": "<endpoint>",
      "headers": { "Authorization": "Bearer ${POPH_MCP_TOKEN}" }
    }
  }
}
```

### Codex

Codex reads `[mcp_servers.<name>]` from `config.toml`. The token comes from an environment
variable named by `bearer_token_env_var`; it is never written in the file:

```toml
[mcp_servers.pop-harness]
url = "<endpoint>"
bearer_token_env_var = "POPH_MCP_TOKEN"
```

```bash
export POPH_MCP_TOKEN='<mcp-key>'
codex mcp add pop-harness --url "<endpoint>" --bearer-token-env-var POPH_MCP_TOKEN
```

### Cursor and VS Code

Cursor reads `mcpServers` from `.cursor/mcp.json` (project) or `~/.cursor/mcp.json` (global). A
remote server sets `url` and `headers`:

```json
{
  "mcpServers": {
    "pop-harness": {
      "url": "<endpoint>",
      "headers": { "Authorization": "Bearer ${env:POPH_MCP_TOKEN}" }
    }
  }
}
```

VS Code uses the same shape under the top-level `servers` key in its `mcp.json`, with
`"type": "http"` on the entry:

```json
{
  "servers": {
    "pop-harness": {
      "type": "http",
      "url": "<endpoint>",
      "headers": { "Authorization": "Bearer ${env:POPH_MCP_TOKEN}" }
    }
  }
}
```

### Claude Desktop (stdio bridge)

Claude Desktop configures local stdio servers only, so it launches the bridge built into the
binary:

```json
{
  "mcpServers": {
    "pop-harness": {
      "command": "poph",
      "args": ["mcp", "stdio", "--url", "<server-base-url>", "--token-env", "POPH_MCP_TOKEN"],
      "env": { "POPH_MCP_TOKEN": "<token>" }
    }
  }
}
```

`--url` is the server base URL without `/mcp`, and `--token-env` names the environment variable
that holds the bearer token (default `POPH_MCP_TOKEN`); the bridge refuses a token passed as an
argument. Note that the bridge calls the REST admin API (`/admin/v1/*`) on behalf of the client,
not `/mcp`. The env token must therefore be a token the REST API accepts (an ordinary `api`
audience org token or an external identity token), not an `mcp`-audience key, which the REST API
rejects with `401`. The bridge builds its catalogue from the server OpenAPI document. Plain
`http` is accepted only for loopback hosts; use `https` otherwise.

### curl

```bash
curl -sS "<endpoint>" \
  -H "Authorization: Bearer $POPH_MCP_TOKEN" \
  -H "Content-Type: application/json" \
  -H "Accept: application/json, text/event-stream" \
  -H "MCP-Protocol-Version: 2026-07-28" \
  -H "Mcp-Method: tools/list" \
  -d '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{"_meta":{"io.modelcontextprotocol/protocolVersion":"2026-07-28","io.modelcontextprotocol/clientInfo":{"name":"curl","version":"1"},"io.modelcontextprotocol/clientCapabilities":{}}}}'
```

For the `2026-07-28` version negotiation, add `MCP-Protocol-Version: 2026-07-28` and
`Mcp-Method: server/discover` headers and call `server/discover` (see
[`scripts/mcp-smoke.sh`](../../scripts/mcp-smoke.sh) for a complete worked example).

## Security model

- **Trusted host.** When `[mcp] public_base_url` is set it is authoritative for the
  protected-resource metadata, the `WWW-Authenticate` challenge and the trusted origin. When it
  is empty, the request `Host` is used only when its host is trusted (`127.0.0.1`, `localhost`,
  `[::1]`, or a host of `[mcp] allowed_origins`); `X-Forwarded-*` headers are never trusted. A
  syntactically valid but untrusted `Host` answers `403`; a malformed one answers `400`.
- **Origin.** A browser `Origin` header that is neither the trusted origin nor listed in
  `[mcp] allowed_origins` answers `403`. Non-browser clients do not send `Origin` and are not
  affected. Allowed origin hosts are also accepted as `Host`.
- **Authentication challenges.** Missing or invalid bearer answers `401` with
  `WWW-Authenticate: Bearer resource_metadata=".../.well-known/oauth-protected-resource/mcp", scope="mcp:read"`.
  Insufficient level answers `403` with `error="insufficient_scope"` and the required scope.
  `GET /.well-known/oauth-protected-resource` and `.../mcp` publish the RFC 9728 metadata.
- **Rate limits.** Per (actor, organization) token buckets: `[mcp] rate_limit_per_minute`
  (default 120) for every call and `[mcp] write_rate_limit_per_minute` (default 30) for write,
  destructive and external calls. Over the limit the call fails with a retry-after hint.
- **Audit.** Every `tools/call` writes one audit row (`action=mcp.tool_call`, `via=mcp`) with the
  tool, actor, key label when a token is used, outcome, HTTP status and duration — never argument
  values. The Console **Recent activity** list reads the same rows.
- **Uploads.** File arguments travel as base64 content, capped by `[mcp] max_upload_bytes`
  (default 10 MiB, never above the server media limit).
- **Secrets.** Keys exist only as hashes at rest. No result, log or audit row contains a secret,
  an authorization header or argument values.

## Troubleshooting

| Symptom | Likely cause | Fix |
|---|---|---|
| `401` on `/mcp` | No token, malformed token, or revoked key | Send `Authorization: Bearer <mcp-key>`; create a new key if revoked |
| `401` on REST with an MCP key | `mcp`-audience keys work only at `/mcp` | Use the key only in the MCP client, or issue an `api` token for REST and for the stdio bridge env |
| `403 insufficient_scope` | Key level below the tool level, or `read_only=true` with a write tool | Use a `write`/`admin` key, or drop `read_only=true` |
| `403` on a browser Origin | Origin not trusted and not in `[mcp] allowed_origins` | Add the origin (and expect its host as `Host`), or set `[mcp] public_base_url` |
| `404` on `POST /mcp` | `[mcp] enabled = false` on the instance | Enable it in `poph.toml` and restart |
| `405` on `GET`/`DELETE /mcp` | Legacy clients use those methods; this server is POST-only | Use a streamable-HTTP client (all setups above) |
| Empty `tools/list` | Org MCP disabled, or no toolset enables a tool the key may call | Enable MCP and the toolsets in **Company → MCP** |
| Rate-limited errors | Burst over the per-minute bucket | Slow down, or raise `[mcp] rate_limit_per_minute` if the workload is legitimate |
| Claude Desktop cannot connect | Bridge env token is an `mcp` key, or `--url` ends in `/mcp` | Use a REST-accepted token in `env`, and the base URL without `/mcp` |

## Sources

Client configuration key names verified on 2026-12-20 against:

- Claude Code: <https://code.claude.com/docs/en/mcp>
- Codex: <https://developers.openai.com/codex/mcp> (`[mcp_servers.<name>]`, `url`,
  `bearer_token_env_var`; CLI `codex mcp add --url ... --bearer-token-env-var ...`, also shown by
  `codex mcp add --help` on codex-cli 0.178.0)
- Cursor: <https://cursor.com/docs/context/mcp> (`mcpServers` with `url` and `headers` in
  `.cursor/mcp.json` / `~/.cursor/mcp.json`)

The MCP protocol itself: <https://modelcontextprotocol.io/specification/2026-07-28>.
