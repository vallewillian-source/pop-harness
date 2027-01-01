# POP Harness admin API

The Harness HTTP server is the same binary as the CLI (`poph serve`). At this stage it exposes the administration
of the resources listed below, health, the metrics and the test chat with `text/event-stream` (HR-22). Console,
routing between instances and retention enter in the following tasks.

```bash
poph migrate            # creates/updates the database (the server refuses to start with an outdated schema)
poph serve              # starts on http://127.0.0.1:7480 (`server.address`/`server.port` configuration)
poph openapi --out api.json   # the same document as /admin/v1/openapi.json
```

`poph serve` with an existing database at a previous version **refuses to start** and says which command to run:

```
the database .../harness.db is at version 0 and the code expects 1: run `poph migrate` with the server
stopped and start it again
```

## Route implementation

The administrative router and OpenAPI registration live in [`crates/poph-server/src/api/mod.rs`](../../crates/poph-server/src/api/mod.rs). Handlers declare their published operation IDs and schema names explicitly so Rust module and function names can change independently of the generated Console client.

## Authentication

Every administrative route under `/admin/v1` requires `Authorization: Bearer <value>`. `[auth].mode` selects where that
value comes from. The default, `token`, is the single local user with an administrative token, and it is
what an existing installation already runs. `GET /admin/v1/ui-config` and the OpenAPI document are public; the
runtime configuration is in [Console runtime configuration](#console-runtime-configuration-get-adminv1ui-config).

### Identity modes

| `[auth].mode` | Accepts | Administrative token | Global token |
| --- | --- | --- | --- |
| `token` (default) | administrative tokens, org and global | yes | `[admin].global_tokens` |
| `external` | JWTs from the configured issuer only | no, `401 unauthorized` | refused at startup |
| `token+external` | both, for migration only | yes | `[admin].global_tokens` |

```toml
[auth]
mode = "token"            # default: single local user, administrative token
# mode = "external"       # external JWT only; administrative tokens are refused
# mode = "token+external" # migration: accepts both
pop_auth = false          # true only when the external identity offers the account screens

[auth.external]
issuer             = "https://auth.example.com"
audience           = "pop-harness"
jwks_url           = "https://auth.example.com/.well-known/jwks.json"
# jwks_file        = "/etc/pop-harness/jwks.json"   # for an isolated network; use one or the other
org_claim          = "org_id"
roles_claim        = "roles"
scope_claim        = "scope"
name_claim         = "name"   # display name of the person; empty disables it
platform_scopes    = ["poph:platform"]
clock_skew_seconds = 60   # 0 to 300

[auth.external.levels]    # external role to level; a role that is not mapped is denied
viewer   = "read"
operator = "write"
manager  = "write"
admin    = "admin"
owner    = "admin"
service  = "write"
```

- `external` refuses to start while `[admin].global_tokens` is not empty: a global token would bypass tenant
  isolation. `token+external` accepts the two modes together and logs a warning; it exists only while an
  installation migrates.
- With `token+external`, an administrative token keeps the format and the scope it has in `token` mode.
- `jwks_url` and `jwks_file` are exclusive; with neither, the server refuses the configuration.
- `pop_auth` (default `false`) declares that the external identity of this installation offers the account
  screens of the Console. It is the explicit signal the Console needs before offering them (login,
  sign-up and password recovery) against the identity HTTP API; an installation with any other issuer keeps the
  `[ui].login_url` handoff and the installation token screen, whatever the mode. It requires `external` or
  `token+external`: in `token` mode the server refuses the configuration. With `pop_auth` on, a legacy
  `[ui].login_url` pointing at an old frontend is ignored by the Console.

### Administrative tokens (`token` and `token+external`)

| Type | Format | Where it lives | Scope |
| --- | --- | --- | --- |
| **org** | `poph_<token uuid>_<secret>` | `admin_tokens` (Argon2 hash of the secret) | its own org only |
| **global** | `pophg_<secret>` | `[admin].global_tokens` (hash) | every org |

- The org token is created by `poph --offline --org <slug> token create --label <label>`. The clear value
  appears **once**, in the creation output; no command and no route return it afterwards (the database keeps
  only the hash of the secret).
- The API finds the record by the uuid in the value and checks the secret against the Argon2 hash
  (`spawn_blocking`, because Argon2 is expensive on purpose).
- An org token **does not** create or remove orgs (`403`), and receives `403` when it asks for another org.
  Token management keeps the legacy policy for `api` tokens: only a global/platform identity creates or revokes
  an `api` token (`403` otherwise). An Admin of the org (an org token with level `admin` or `null`, or an
  external org admin without platform status) creates `mcp` tokens for its own org and revokes its own-org `mcp`
  tokens; read and write levels answer `403`, and another org answers `403` (or `404` for an id of another org).
  Listing and showing tokens are Admin routes on the org path, allowed to an own-org Admin.
- A revoked token (`poph token delete`) stops authenticating immediately.
- There is no token update: the secret never changes. To replace a token, create another one and revoke the
  previous one.
- Tokens created before this format (hash of the whole value, no uuid in the value) **no longer authenticate**:
  create them again with `poph token create`. The old record can still be revoked normally.
- An org token carries an **access level** and an **audience**. The level (`read`, `write` or `admin`; absent or
  `null` keeps the previous `admin` behaviour) caps every request the token makes: `read` reaches read routes and
  the personal-read POSTs, `write` adds write routes, and `admin` adds the admin routes (tokens and backup; org
  deletion still requires a global/platform identity). A level below the route's requirement answers
  `403 forbidden`. The audience is `api` (default) or
  `mcp`; an `mcp` token is accepted only by the `/mcp` in-process executor, which marks its internal calls, and
  answers `401 unauthorized` on every REST route. Global tokens always have the platform level and the `api`
  audience.
- `poph --offline --org <slug> token create --label <label> [--level read|write|admin] [--audience api|mcp]`
  sets both fields; `POST /admin/v1/orgs/{org_id}/tokens` takes the same optional `access_level` and `audience` in
  the body, and `GET /admin/v1/orgs/{org_id}/tokens?audience=api|mcp` filters the list. `TokenJson` returns
  `access_level` (`null` = admin) and `audience`; the clear value still appears only in the creation response.

### External identity (`external` and `token+external`)

The external token is a JWT signed with EdDSA (Ed25519), `typ = JWT`, and `kid` naming the key in the JWKS. The
key set comes from `jwks_url` or from `jwks_file`; when a `kid` is unknown, the verifier fetches the key set once
more before refusing the token. There is no shared secret and no token issued by the server.

Accepted claims:

| Claim | Type | Meaning |
| --- | --- | --- |
| `iss` | string | issuer URL; must equal `[auth.external].issuer` |
| `aud` | string or array | must contain `[auth.external].audience` |
| `sub` | string | the person (`usr_<hex>`) or the service (`client:<client_id>`) |
| `name` | string, optional | display name of the person, named by `name_claim`; remembered in `actor_profiles` and used in the internal chat |
| `org_id` | string, optional | active organization; absent on a platform token without an org |
| `roles` | array | organization roles, mapped to a level by `[auth.external.levels]` |
| `scope` | array, optional | service scopes; `platform_scopes` grants platform actions |
| `sid` | string, optional | session id |
| `amr` | array | authentication method, for example `pwd`, `mfa`, `client_secret` or `pat` |
| `jti` | string | token id |
| `iat`, `exp`, `nbf` | seconds | `exp` and `nbf` are checked with the `clock_skew_seconds` tolerance |

The claim names are configurable through `org_claim`, `roles_claim`, `scope_claim` and `name_claim`. The
organization name and the Matrix user id come from the database, never from the token. The display name comes
from the claim named by `name_claim`, which defaults to `name`; an empty value disables it, and a token without
the claim still authenticates. The Harness remembers the name per actor in `actor_profiles`
([`data.md`](data.md) §4) and uses it as the `author_name` of new internal messages and in the internal chat.
When no name is known, it resolves from the stored profile, then from the newest `messages.author_name` of the
actor, then from the short id.

### Organizations and levels

An organization gets an external identifier in `orgs.external_tenant_id` (text, nullable, unique), accepted by
`POST /admin/v1/orgs` and `PATCH /admin/v1/orgs/{id}`. The claim named by `org_claim` is resolved through that
column to the organization in the Harness and compared with the organization in the path. An organization in the
path that is not the one the claim resolves to is `403 forbidden`. A token without an organization is a platform
token and reaches only platform actions.

Permission is deny-by-default. `[auth.external.levels]` maps each external role to one of four levels; a role
that is not mapped is denied with `403 forbidden`.

| Level | Allows |
| --- | --- |
| `read` | `GET` routes inside the organization |
| `write` | mutations inside the organization |
| `admin` | administrative tokens, organization export and import, organization deletion |
| `platform` | creating organizations and reloading the cluster; granted by the `poph:platform` scope |

A service scope is independent of the role levels. It grants only the routes that name it, it does not raise the
level of a role, and a role does not grant a scope. `poph:calendar-context` is the scope of the internal calendar
reads (`/v1/internal/calendars/…`): the token must carry it and its `org_id` claim must resolve to an organization,
otherwise those routes answer `403`. They are not under `/admin/v1` and take no organization in the path.
`popflow:editor` is the delegated POP Flow editor credential; it narrows an external token to the routes of
[the Flow scope](#flow-scope-for-the-pop-flow-editor-pf-06).

`poph:actor-offboard` is the scope of `POST /v1/internal/actors/offboard`, the internal route the account service calls when
an account is removed from a tenant. The token must be an external identity signed by the configured issuer for
the `pop-harness` audience, carry that exact scope, carry no role and carry an `org_id` claim that resolves to the
organization; admin tokens, ordinary roles and other scopes answer `403`, and a token whose `iat` is older than
the actor's issuing cutoff answers `401` on every protected route, including the SSE endpoints. The body is only
`event_id`, `actor_id` and `cutoff` (RFC3339); the tenant comes only from the claim, and a fractional
`cutoff` is rounded up to the next whole second, so a token issued in the same second is already older
than the cut. Repeating a committed
`event_id` answers the stored receipt with `applied: false`, and an `event_id` reused with another payload or a
cutoff that does not advance the stored cutoff answers `409`. The route is internal to the cluster and is not
part of the public Console gateway.

### Errors

| Code | Status | When |
| --- | --- | --- |
| `unauthorized` | 401 | no token, malformed token, administrative token in `external` mode, `mcp`-audience token on a REST route, wrong signature, `iss` or `aud` mismatch, `exp` or `nbf` outside the tolerance, unknown or revoked key, unknown or revoked administrative token, external token issued before the actor's offboarding cutoff |
| `forbidden` | 403 | organization in the path differs from the one resolved from the token, role without a mapped level, token level or action above the requirement, org token on a platform action without `poph:platform`, actor-offboarding request without the exact scope or carrying a role |

Both keep the common error format below. Only `401` carries `WWW-Authenticate`.

### Audit actor

`actor_id()` follows the identity origin and is what an audit row and the Case `actor_ref` record:

| Identity | `actor_id()` |
| --- | --- |
| org administrative token | `token:<token id>` |
| global administrative token | `global:<label>` |
| external JWT | `user:<sub>` |

### Cluster

Forwarding does not change the identity model: the owning instance receives the original `Authorization` and
verifies it with its own configuration and its own JWKS cache. See [`cluster.md`](../concepts/cluster.md#identity-in-cluster-mode).

## Errors

Single format across the API (PRD §8.1):

```json
{ "code": "validation_error", "message": "field `slug` invalid", "details": { "field": "slug", "reason": "..." } }
```

| Code | Status | When |
| --- | --- | --- |
| `unauthorized` | 401 | without a token, malformed, unknown or revoked token |
| `forbidden` | 403 | org token outside its own org; action that requires a global token |
| `not_found` | 404 | record that does not exist (in the org of the token) |
| `invalid_id` | 400 | id that is not a UUID v7, or unreadable cursor |
| `precondition_required` | 428 | `PATCH` without `If-Match` |
| `validation_error` | 400 or 422 | field refused by the validation (the org-level integration routes answer `422` for their department, assistant and WhatsApp validation) |
| `department_required` | 422 | a WhatsApp channel without an assistant omits `department_id` while the organization has at least one active department |
| `invalid_request` | 400 | invalid JSON, body that does not match the contract |
| `version_conflict` | 412 | `If-Match` different from the current version |
| `reauth_required` | 403 | tray approval with a destructive item and a missing or stale JWT `auth_time`; nothing executes |
| `conflict` | 409 | repeated slug/name, org with agents without `?force=true`, category with products or linked agents without `?force=true`, product in cart items without `?force=true` |
| `integration_not_whatsapp` | 409 | WhatsApp route on an integration of another `kind` |
| `whatsapp_not_configured` | 409 | server without an Evolution runtime (`[evolution].url_base`/`EVOLUTION_API_KEY`): a new or changed reusable explicit `evolution_instance_name` is refused and no client can be built for the instance (derived-name creation and established bindings remain, and an integration without a configured or declared instance name still pairs under its derived name) |
| `evolution_refused` | 502 | Evolution answered with an HTTP error (detail in `details.evolution_status`) |
| `evolution_unavailable` | 503 | it was not possible to talk to Evolution (network, deadline), or a runtime exists but no client can be built for the instance (`EVOLUTION_API_KEY` missing is `409 whatsapp_not_configured`, above) |
| `evolution_without_qr` | 502 | Evolution answered the pairing without a QR and without a pairing code |
| `evolution_invalid_response` | 502 | the Evolution response is not usable for the operation |
| `webhook_registration_failed` | 502 | the per-instance webhook could not be registered at pairing time (`details.operation`, plus `details.evolution_status` when Evolution gave one) |
| `invalid_number` | 422 | the pairing `number` is not 10 to 15 digits only |
| `evolution_failed` | 502 | another failure when talking to Evolution (unusable response, media, blob) |
| `invalid_backup` | 400 | corrupted backup file, of another format or of an unknown version (detail in `details.version` when it is the version) |
| `backup_incomplete` | 409 | org export with a library file without content on the disk (the export does not come out halfway) |
| `import_overwrites` | 409 | backup import that would update rows that already exist in the org, without `?overwrite=true` (detail in `details.tables`, `details.lines`, `details.examples`); nothing was written |
| `payload_too_large` | 413 | body above the cap of the route (backup import 64 MB, test chat message 24 MB, webhook 1 MB) |
| `file_too_large` | 413 | conversation file above `[media] max_file_bytes` on an upload route (`details.limit_bytes`; a file of exactly the limit passes) |
| `file_type_not_accepted` | 415 | conversation upload content is not an accepted image, PDF, Office, OpenDocument, text, audio or video type (executables, scripts, SVG and archives are refused; the real type is checked from the content) |
| `files_not_supported` | 409 | file upload on a conversation whose channel is not `whatsapp` (internal chat has its own route) |
| `storage_unavailable` | 503 | media store unavailable during a Console upload; nothing is recorded, the caller may retry |
| `idempotency_conflict` | 409 | `client_message_id` already used for another message or file content |
| `invalid_cluster` | 400 | invalid `cluster.toml` on the reload: the previous map stays in use (detail in `details.problems`) |
| `invalid_signature` | 401 | forwarding between instances with a peer header (including the nonce) missing/unreadable/malformed, wrong signature, timestamp outside the window, unknown instance or repeated nonce |
| `invalid_signature` | 403 | conversation attachment request that sends `exp` or `sig` with an invalid or expired signature |
| `forwarding_loop` | 421 | a request already forwarded would need to be forwarded again (`x-poph-hop > 1`) or the org does not live on this instance according to the map |
| `map_divergent` | 421 | the cluster map of whoever forwarded is not the one of this instance (detail in `details.fingerprint_received` and `details.fingerprint_local`) |
| `instance_outside` | 503 | the instance that owns the org did not answer the forwarding (detail in `details.instance` and `details.url`) |
| `conversation_closed` | 409 | conversation closed and not reopenable (`internal`, `assistant` or a non-eligible channel): nothing changes, nothing is audited |
| `conversation_without_assistant` | 409 | `handback` or a reopen to the AI of a conversation whose channel has no assistant: nothing changes |
| `case_closed` | 409 | the Case is already closed: it opens no flow, does not act, does not abandon and does not close again |
| `execution_active` | 409 | the Case already has an active flow execution; nothing is opened |
| `flow_not_allowed` | 403 | flow not released to the Case's agent; no execution is opened |
| `invalid_action` | 409 | action the engine does not accept in that step, including an action only the agent may make |
| `invalid_fields` | 400 | fields sent do not match the current step |
| `invalid_rule` / `rule_limit` | 400 | flow rule refused by the engine (a defect of the published flow, or cost above the limit) |
| `invalid_flow` | 422 | script does not pass the validation; `details.diagnostics` brings code, severity, message, line and column; nothing is written |
| `flow_not_published` | 409 | the flow only has a draft; `diff` and `preview` ask for a published revision |
| `max_flows_per_org` | 409 | the org reached the maximum of flows (`details.flows` and `details.limit`); nothing is created |
| `max_flows_per_agent` | 409 | more than 20 flows released to one agent; nothing changes |
| `ir_divergent` | 409 | the stored IR does not match the published text; the read fails closed |
| `internal` | 500 | unexpected failure (message without SQL nor internal path) |

A route that does not exist answers `404 not_found` and a wrong method on an existing route answers
`405 method_not_allowed`, both in the same `{code, message, details}` format — the client never
receives an empty body. The `WWW-Authenticate` header only appears on `401`.

The Console and the scripts match by `code`, never by `message`.

## Routes

| Method | Route | Token | Observation |
| --- | --- | --- | --- |
| GET/POST | `/admin/v1/orgs` | global creates; org lists only its own | |
| POST | `/admin/v1/orgs/example` | **global** | Creates the example company (fictional store with one assistant, articles, products and three suggested questions) through the backup import; repeated calls return it without duplicating |
| GET/PATCH/DELETE | `/admin/v1/orgs/{org_id}` | global; org on its own | `DELETE` with agents asks for `force` |
| GET/POST | `/admin/v1/orgs/{org_id}/tokens` | Admin route: org Admin on its own org; global on any org | `POST` returns the value **once**; body accepts optional `access_level` and `audience`; an org Admin creates `mcp` keys only, `api` keys remain global-only; `GET` lists (filters with `audience=api` or `audience=mcp`) |
| GET/DELETE | `/admin/v1/orgs/{org_id}/tokens/{token_id}` | Admin route: org Admin on its own org; global on any org | `GET` returns `access_level` and `audience`; `DELETE` revokes (org Admin revokes own-org `mcp` keys only, `api` keys remain global-only) |
| GET/POST | `/admin/v1/orgs/{org_id}/categories` | scope of the org | |
| GET/PATCH/DELETE | `/admin/v1/orgs/{org_id}/categories/{category_id}` | scope of the org | `PATCH` requires `If-Match`; `DELETE` with products or linked agents asks for `force=true` (without it: 409, nothing deleted; with it: deletes the products and removes the category from the agents) |
| GET/PATCH/DELETE | `/admin/v1/orgs/{org_id}/products/{product_id}` | scope of the org | `PATCH` requires `If-Match`; `DELETE` of a product that is in cart items asks for `force=true` (without it: 409 with `details.cart_items` and `details.carts`, nothing deleted; with it: deletes, and the items stay in the cart with the price recorded, as "product removed from the catalogue"). A product without a cart deletes without `force` |
| GET/POST | `/admin/v1/orgs/{org_id}/departments` | scope of the org | |
| GET/PATCH/DELETE | `/admin/v1/orgs/{org_id}/departments/{department_id}` | scope of the org | `PATCH` requires `If-Match` |
| GET/POST | `/admin/v1/orgs/{org_id}/integrations` | scope of the org | list (`limit`/`cursor`, `owner_actor_id` filter) and create (`owner_actor_id` requires the manager authority); the integration JSON carries `agent_id`, `owner_kind` and `owner_actor_id` |
| GET/PATCH/DELETE | `/admin/v1/orgs/{org_id}/integrations/{integration_id}` | scope of the org | `PATCH` requires `If-Match`; `agent_id` accepts an active assistant id or `null` (with `config_json.department_id` when the organization has active departments); `owner_actor_id` accepts a member actor id or `null` (released); both change the owner and re-point non-closed conversations and open Cases in the same transaction |
| POST/GET/POST | `…/orgs/{org_id}/integrations/{integration_id}/whatsapp/{qrcode,state,disconnect}` | scope of the org | pairing, state and disconnection; `If-Match` on both writes |
| GET/POST | `…/agents/{agent_id}/integrations` | scope of the org | per-agent list and create; the routes are unchanged and their JSON also carries `agent_id`, `owner_kind` and `owner_actor_id` |
| POST/GET/POST | `…/agents/{agent_id}/integrations/{integration_id}/whatsapp/{qrcode,state,disconnect}` | scope of the org | pairing, state and disconnection; `If-Match` on both writes |
| GET | `…/agents/{agent_id}/files/{file_id}/content` | scope of the org | bytes of the library file (`Content-Type` recorded, `Content-Disposition` with the name, sha256 in `x-content-sha256`) |
| GET/PUT | `…/agents/{agent_id}/files/{file_id}/fields` | scope of the org; write level to save | variable fields of a PDF template: `GET` inspects the PDF on first read, stores the template and answers `ETag`; `PUT` requires `If-Match` (`412` stale version, `422` invalid fields or unsupported document) |
| POST | `…/agents/{agent_id}/files/{file_id}/fields/preview` | write level | `application/pdf` generated from `{fields, values}` without writing a file or template; `422 text_does_not_fit` with `details.fields` |
| DELETE | `…/agents/{agent_id}/files/{file_id}` | write level | deletes a library file; `409 document_in_use` with `details.flows` when an active published flow or an active execution uses it; deleting removes its document template |
| GET | `/admin/v1/orgs/{org_id}/documents` | scope of the org; the POP Flow credential reads it | PDF documents of the org (`search`, `limit`, `cursor`): `{id, name, agent: {id, name}, status, version, fields: [{key, label, type, page}]}` |
| GET | `/admin/v1/orgs/{org_id}/documents/{file_id}` | scope of the org; the POP Flow credential reads it | one item of the document list (`404` when missing or not a PDF) |
| GET | `…/agents/{agent_id}/test-chat/{conversation_id}/messages/{message_id}/attachments/{attachment_id}/content` | scope of the org | bytes of the attachment of a test chat message (same range and displayable MIME rules as conversation attachments) |
| GET | `/admin/v1/orgs/{org_id}/backup` | scope of the org | snapshot file of the org (`poph-backup-org` v1) as an attachment; `?with_conversations=true` includes the history (default: no) |
| POST | `/admin/v1/orgs/{org_id}/backup/import` | scope of the org | raw `application/json` body (cap of 64 MB) with the file from `…/backup`; rebuilds the org of the path and returns the report. Without `?overwrite=true`, it refuses (`409 import_overwrites`) when it would update an existing row |
| GET | `/admin/v1/orgs/{org_id}/contacts` | scope of the org | org or channel contact list (`integration_id`, `q`, `offset`, `limit`); see [Contacts](#contacts) |
| GET | `/admin/v1/orgs/{org_id}/contacts/sources` | scope of the org | visible channels with the `contacts` capability |
| GET | `/admin/v1/orgs/{org_id}/contacts/{contact_id}` | scope of the org | contact detail (by the id a list returned) |
| POST | `/admin/v1/orgs/{org_id}/contacts/sync` | write level on a visible channel | requests a channel sync; `202` |
| GET | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/channels` | scope of the org | channels that can talk to the contact, with `available`/`reason` |
| POST | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/conversations` | write level | starts (or reports) a conversation; `201` created, `200` repeated `client_message_id` |
| POST | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/refresh` | write level on a visible channel | refreshes stored profile details from the channel (rate-limited) |
| GET | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/avatar` | scope of the org | contact picture bytes from the avatar cache |
| GET | `/admin/v1/orgs/{org_id}/active-contact/targets` | write level for an identified person | contacts of the org and of its compatible channels grouped in sections (`q`, `source`, `cursor`, `limit`) |
| POST | `/admin/v1/orgs/{org_id}/active-contact/check` | write level for an identified person | verifies the number on the selected line and previews the reopen without writing |
| POST | `/admin/v1/orgs/{org_id}/active-contact` | write level for an identified person | creates, reopens or takes over a conversation; `201` created, `200` otherwise |
| GET | `/admin/v1/orgs/{org_id}/manifests` | scope of the org | plugins declared in `[plugins].integrations`: one item per `kind` with `name`, `version` and `situation` (`ok`/`unavailable`) |
| GET | `/admin/v1/orgs/{org_id}/manifests/{kind}` | scope of the org | manifest of the plugin declared in `[plugins].integrations`: capabilities, limits and JSON Schema of configuration and secrets |
| GET | `/admin/v1/orgs/{org_id}/capabilities` | scope of the org | capabilities of the instance without any secret or address: `llm.configured` and `llm.default_model` (the instance `[llm]`), `search.ready` (the turn engine has the knowledge base), `handoff.native_tool` (the turn engine is built), `contacts.available` (the instance serves the contacts read and synchronization API) and `active_contact.available` (the instance serves the active contact routes) |
| POST | `/admin/v1/cluster/reload` | **global** | rereads the `cluster.toml` in the live process and swaps the map; an invalid file keeps the previous map (`400 invalid_cluster`) |
| GET/PUT | `/admin/v1/instance/model` | **global** | managed instance model settings: effective address, model, source and read-only per field, `has_key` boolean (never the key) and reload state; `PUT` saves encrypted in `managed.json` and requests the in-process reload (`409 read_only_field`, `409 reload_in_progress`, `409 managed_mode_required`) |
| GET | `/admin/v1/instance/update` | **global** | state of the daily public release check: `enabled`, `current_version`, `latest_version`, `available`, `urgent`, `checked_at`, `notes`, `url` and `command`; requires a platform identity |
| POST | `/admin/v1/instance/model/test` | **global** | short OpenAI-compatible request with one tool against the candidate or effective settings; stable states (`ok_with_tool`, `ok_without_tool`, `no_connection`, `key_refused`, `model_not_found`, ...); internal addresses allowed, no redirects, 10 s timeout, provider body never returned |
| GET | `/healthz` | — | `{status, version, uptime_seconds, databases}` and, in cluster mode, `instance_id` and `cluster_map_fingerprint`; 503 if the database does not answer |
| GET | `/metrics` | — | Prometheus text |
| GET | `/v1/internal/calendars/context/{case_id}?effect_id=…` | service scope `poph:calendar-context` of the org | read-only context of one Case effect: owning agent, human assignee and the effect sequence; `404` for another case or organization |
| GET | `/v1/internal/calendars/agents` | service scope `poph:calendar-context` of the org | agent catalog of the organization, sorted by name |
| POST | `/v1/internal/actors/offboard` | service scope `poph:actor-offboard` of the org, no role | body `{event_id, actor_id, cutoff}`; idempotent receipt, tenant only from the claim |
| GET | `/admin/v1/ui-config` | — | public: resolved `[ui]` configuration of the Console (product name, logo, external login, help, theme, links, the opt-in POP Flow flag and the generic Console modules); presentation values only, no secret |
| GET | `/admin/v1/openapi.json` and `/openapi.json` | — | OpenAPI 3.1 generated by utoipa |

## Console runtime configuration (`GET /admin/v1/ui-config`)

Public route: it needs no `Authorization` header and answers `200` with the resolved `[ui]` block of `poph.toml`.
The Console reads it at load to dress itself. The keys, defaults and validation rules are in
[`configuration.md`](configuration.md#console-customization-ui), and what the Console does with each value is in
[`console.md`](console.md#runtime-configuration).

```json
{
  "product_name": "Example Support",
  "logo_url": "https://cdn.example.com/brand/logo.svg",
  "login_url": "https://example.com/login",
  "return_param": "return_to",
  "token_param": "token",
  "help": {
    "text": "Talk to the Example support team",
    "url": "https://example.com/support"
  },
  "theme": {
    "accent": "#0a84ff",
    "accent-hover": "#3399ff"
  },
  "links": [
    { "label": "Plan and billing", "url": "https://example.com/billing" }
  ],
  "auth_mode": "token",
  "pop_auth": false,
  "pop_flow": false,
  "default_locale": "pt-BR",
  "max_file_bytes": 104857600,
  "modules": [
    {
      "id": "example-module",
      "route": "example",
      "label": { "en-US": "Example", "pt-BR": "Exemplo" },
      "icon": "grid",
      "assets": "/_example-module/",
      "api": "/v1/example-module/",
      "credential": "session"
    }
  ]
}
```

| Field | Type | Content |
| --- | --- | --- |
| `product_name` | string | product name shown by the Console; non-empty, up to 120 characters |
| `logo_url` | string | empty or absolute `http(s)` URL of the logo |
| `login_url` | string | empty (built-in login) or absolute `http(s)` URL of the external login |
| `return_param` | string | query parameter that carries the Console return URL |
| `token_param` | string | URL fragment parameter that carries the returned token |
| `help.text` | string | text of the Help support card; empty when unset, up to 120 characters |
| `help.url` | string | empty or absolute `http(s)` URL; when set, the support card becomes an external link |
| `theme` | object | one entry per token configured under `ui.theme`: the key is a SofaUI token name, the value a `#RGB`, `#RRGGBB` or `#RRGGBBAA` colour; a token without an entry keeps the SofaUI default |
| `links` | array | items of `[[ui.links]]`, each with `label` (non-empty, up to 80 characters) and `url` (absolute `http(s)`) |
| `auth_mode` | string | `[auth].mode` of the server: `token`, `external` or `token+external` |
| `pop_auth` | boolean | `[auth].pop_auth` of the server: `true` when the external identity offers the account screens |
| `pop_flow` | boolean | `[ui].pop_flow`: `true` when the Console mounts the opt-in POP Flow extension |
| `default_locale` | string | `[ui].default_locale`: `pt-BR` or `en-US`; empty when unset |
| `max_file_bytes` | number | `[media] max_file_bytes`: per-file limit of conversation media; default 104,857,600 |
| `modules` | array | items of `[[ui.modules]]`, each with `id` (slug), `route` (one segment under `/orgs/:orgId/`), `label` (object by locale with `en-US` required), `icon` (SofaUI icon name in kebab case without the `Icon` prefix), `assets` (`/_<slug>/` prefix), `api` (`/v1/<slug>/` prefix) and `credential` (only `session`); the field is omitted when no module is configured |

- Without `[ui]`, the response carries the defaults: `POP Harness`, empty `logo_url`, empty `login_url`,
  `return_to`, `token`, empty `help`, empty `theme`, empty `links`, `pop_flow` off, empty `default_locale`,
  `max_file_bytes: 104857600` and no `modules` field. `max_file_bytes` follows `[media] max_file_bytes` of
  the instance.
- The values are product text: the route returns them verbatim and never translates them.
- The values are resolved when the process starts; a change to `poph.toml` requires restarting `poph serve`.
- The route carries no secret: it publishes only the `[ui]` presentation values, and no token, key, environment
  variable, organization data or other section of the configuration appears in the response or its errors.

## Organization deletion

`DELETE /admin/v1/orgs/{org_id}` deletes everything inside the organization. The API requires `force`
when the organization has agents. The CLI (`poph org delete`) checks the content first — agents,
categories, departments and tokens — and requires `--force` when anything is inside; with `--force`
it deletes the organization and the products of its categories. The check runs before the repository
call because the delete reports the agent count only after deleting.

**Pagination:** `?limit=1..200` (default 50) and `?cursor=<next_cursor>`. The response is
`{ "items": [...], "next_cursor": "<uuid>" | null }`. The cursor is the last id of the page (UUID v7,
sortable by time) and it is exclusive.

**Concurrency:** every edit (`PATCH`, and the org `PATCH`) asks for `If-Match: <version>`. Without the
header: `428`; with an old version: `412 version_conflict` with `details.expected_version` and
`details.current_version`.

## Metrics (`/metrics`)

Text in the Prometheus exposition format. The ones the server updates on every read:

- `poph_process_memory_bytes` — resident RAM of the process (read from `/proc/self/status`);
- `poph_turn_queue` and `poph_output_queue` — pending in every org (input and output);
- `poph_harness_db_bytes` and `poph_rag_db_bytes` — size of each database.

The catalogue also registers `poph_agents_loaded`, `poph_conversations_active` and the histogram
`poph_latency_step_seconds` (steps of the turn), besides the counters of calls and errors of LLM,
Jev and Evolution. The gauges that depend on the turn engine appear at zero until the engine is on in the server;
whoever fills the latency is the turn, not the HTTP. The avatar cache adds the `poph_avatars_*` counters and the
gauge listed under [Contact avatars](#contact-avatars), and the Evolution operation counters
`poph_calls_evolution_find_contact_picture_total` and `poph_calls_evolution_profile_picture_url_total`.

### Matrix module metrics (`poph_matrix_*`)

These only appear after the Matrix module is prepared in the process: with `[matrix]` off, no
`poph_matrix_*` enters `/metrics`. Whoever prepares it (the wiring in `poph serve`, MX-20) calls
`State::metrics_matrix()`, which returns `None` when the module is not on in this instance, and passes
the handle to the loop (`MirrorMatrix::with_metrics`), to the attendant's delivery
(`ResponseDoAttendant::with_metrics`) and to the real destination (`TargetReal::with_metrics`). Calling it twice
returns the same handle; nothing is duplicated in the output. There are no labels per org: the lag is the worst among
the linked orgs.

- `poph_matrix_cursor_age_seconds` — age, in seconds, of the oldest message that has not been mirrored yet. It
  rises while Synapse refuses and goes back to zero when the loop reaches the end.
- `poph_matrix_ready_rooms_total` — rooms that became ready in this pass, created now or finished after a crash. It
  does not separate the two.
- `poph_matrix_mirrored_messages_total` — Harness messages delivered to Synapse.
- `poph_matrix_responses_queued_total` — attendant answers written for sending to the customer.
- `poph_matrix_responses_duplicated_total` — Synapse resends of an answer already written: nothing was sent again.
- `poph_matrix_responses_conversation_closed_total` — answers whose conversation was already closed: they did not go
  to the customer, only the notice in the room.
- `poph_matrix_rooms_unknown_total` — events of a room this Harness does not recognise: nothing written.
- `poph_matrix_asset_notices_total` — media notices of the attendant written in the room (sending a file through
  Element does not exist in phase 1).
- `poph_matrix_transient_errors_total` and `poph_matrix_definitive_errors_total` — calls to Synapse that failed,
  by class. `429` counts as transient.
- `poph_matrix_responses_429_total` — `429` responses (rate limit) from Synapse.
- `poph_matrix_attempts_total` — calls to Synapse made by the mirror, including the ones that failed.
- `poph_matrix_isolated_messages_total` — messages kept in `matrix_failures` (invalid format or repeated definitive
  failure). They do not come back on their own.
- `poph_matrix_latency_synapse_seconds` — duration of each event send and of each room provisioning made by the
  mirror.

Logs of the module: org, conversation and short code of the error (for example `M_FORBIDDEN` or
`armazenamento_indisponivel`). Customer text, phone, message body nor token go there; the test
`canary_value_never_appears_in_module_log` checks that.

Limits: the calls of the Application Service receiver do not count (the receiver only receives, it does not call
Synapse). The latency is measured per operation of the mirror, not per individual HTTP call of the Matrix client.

`/healthz` and `/metrics` stay outside `/admin/v1` and without authentication: the server listens only on its own
machine by default and the two routes return no customer data. When changing `server.address` to the network,
whoever protects it is the proxy.

### Media store metrics (`poph_media_*`)

Registered at startup with the other base metrics and updated by the media store and the reconciler:

- `poph_media_store_ops_total{op,outcome}` — one per store operation, `op` in `put`, `get`, `head_object`,
  `head_bucket`, `delete`, `list`, `outcome` in `ok` or `error`. The startup bucket check records `head_bucket`.
- `poph_media_uploads_total{source,outcome}` — attachment uploads by `source` (`console` or `whatsapp` for the
  inbound download, `reconciler` for the periodic pass) and `outcome` (`ok` or `error`).
- `poph_media_pending_uploads` — attachments waiting for the store, set by the reconciliation pass and zero when
  no row is pending.

With `[media] backend = "disk"` the upload counters stay at zero (the local copy is the store) and the pending
gauge stays at zero.

## TypeScript client of the Console

The Console does not write the client by hand: it comes from the OpenAPI.

```bash
bash console/gen-api.sh                 # grava console/src/api/schema.d.ts
bash console/gen-api.sh --url http://127.0.0.1:7480
```

The script runs `poph openapi` (or reads `/admin/v1/openapi.json` from a running server) and calls
`openapi-typescript` through `npx` (the first run needs network; afterwards it stays in the npm cache).
It fails if the file comes out empty or without `export interface paths`.

## Inventory of routes — parity, version, audit and isolation

One line per operation published in the OpenAPI. The table is checked by a test
(`api_docs_cover_all_published_routes`, in `crates/poph-server/tests/api.rs`): publishing a new route
without documenting it here, documenting a route that does not exist, or swapping a column (412, audit,
isolation) makes the test fail.

Columns:

- **CLI** — there is an equivalent operation in the CLI (`yes`) or the resource has no command (`exception`, with the
  reason). Integrations and conversations are declared exceptions: the API is the reference.
- **412** — the edit requires `If-Match` and returns `412 version_conflict` with an old version (`yes`), or the
  operation edits nothing (`n/a`).
- **Audit** — the write records an identified actor in `audit_log` (`yes`) or the operation is a read (`n/a`). It
  never keeps the value of the token.
- **Isolation** — the route is scoped by org: a token of org A receives 403/404 in the collections and items of org B.

| Resource | Method | Path | CLI | 412 | Audit | Isolation |
| --- | --- | --- | --- | --- | --- | --- |
| Organisations | GET | `/admin/v1/orgs` | yes | n/a | n/a | yes |
| Organisations | POST | `/admin/v1/orgs` | yes | n/a | yes | yes |
| Example org | POST | `/admin/v1/orgs/example` | exception: the CLI has no example org command | n/a | yes | yes |
| Organisations | GET | `/admin/v1/orgs/{org_id}` | yes | n/a | n/a | yes |
| Organisations | PATCH | `/admin/v1/orgs/{org_id}` | yes | yes | yes | yes |
| Organisations | DELETE | `/admin/v1/orgs/{org_id}` | yes | n/a | yes | yes |
| Tokens | GET | `/admin/v1/orgs/{org_id}/tokens` | yes | n/a | n/a | yes |
| Tokens | POST | `/admin/v1/orgs/{org_id}/tokens` | yes | n/a | yes | yes |
| Tokens | GET | `/admin/v1/orgs/{org_id}/tokens/{token_id}` | yes | n/a | n/a | yes |
| Tokens | DELETE | `/admin/v1/orgs/{org_id}/tokens/{token_id}` | yes | n/a | yes | yes |
| MCP | GET | `/admin/v1/orgs/{org_id}/mcp` | exception: the CLI has no MCP settings command | n/a | n/a | yes |
| MCP | PUT | `/admin/v1/orgs/{org_id}/mcp` | exception: the CLI has no MCP settings command | n/a | yes | yes |
| MCP | GET | `/admin/v1/orgs/{org_id}/mcp/activity` | exception: the CLI has no MCP activity command | n/a | n/a | yes |
| Categories | GET | `/admin/v1/orgs/{org_id}/categories` | yes | n/a | n/a | yes |
| Categories | POST | `/admin/v1/orgs/{org_id}/categories` | yes | n/a | yes | yes |
| Categories | GET | `/admin/v1/orgs/{org_id}/categories/{category_id}` | yes | n/a | n/a | yes |
| Categories | PATCH | `/admin/v1/orgs/{org_id}/categories/{category_id}` | yes | yes | yes | yes |
| Categories | DELETE | `/admin/v1/orgs/{org_id}/categories/{category_id}` | yes | n/a | yes | yes |
| Departments | GET | `/admin/v1/orgs/{org_id}/departments` | yes | n/a | n/a | yes |
| Departments | POST | `/admin/v1/orgs/{org_id}/departments` | yes | n/a | yes | yes |
| Departments | GET | `/admin/v1/orgs/{org_id}/departments/{department_id}` | yes | n/a | n/a | yes |
| Departments | PATCH | `/admin/v1/orgs/{org_id}/departments/{department_id}` | yes | yes | yes | yes |
| Departments | DELETE | `/admin/v1/orgs/{org_id}/departments/{department_id}` | yes | n/a | yes | yes |
| Agents | GET | `/admin/v1/orgs/{org_id}/agents` | yes | n/a | n/a | yes |
| Agents | POST | `/admin/v1/orgs/{org_id}/agents` | yes | n/a | yes | yes |
| Agents | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}` | yes | n/a | n/a | yes |
| Agents | PATCH | `/admin/v1/orgs/{org_id}/agents/{agent_id}` | yes | yes | yes | yes |
| Agents | DELETE | `/admin/v1/orgs/{org_id}/agents/{agent_id}` | yes | n/a | yes | yes |
| Agents | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar` | exception: the CLI has no agent avatar command | n/a | n/a | yes |
| Agents | PUT | `/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar` | exception: the CLI has no agent avatar command | n/a | yes | yes |
| Agents | DELETE | `/admin/v1/orgs/{org_id}/agents/{agent_id}/avatar` | exception: the CLI has no agent avatar command | n/a | yes | yes |
| Agent flows | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/flows` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Agent flows | PUT | `/admin/v1/orgs/{org_id}/agents/{agent_id}/flows` | exception: CLI comes in FX-31 | yes | yes | yes |
| Instructions | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions` | yes | n/a | n/a | yes |
| Instructions | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions` | yes | n/a | yes | yes |
| Instructions | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current` | yes | n/a | n/a | yes |
| Instructions | PATCH | `/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current` | yes | yes | yes | yes |
| Instructions | DELETE | `/admin/v1/orgs/{org_id}/agents/{agent_id}/instructions/current` | yes | n/a | yes | yes |
| Knowledge base | GET | `/admin/v1/orgs/{org_id}/knowledge` | yes | n/a | n/a | yes |
| Knowledge base | POST | `/admin/v1/orgs/{org_id}/knowledge` | yes | n/a | yes | yes |
| Knowledge base | GET | `/admin/v1/orgs/{org_id}/knowledge/{group_id}` | yes | n/a | n/a | yes |
| Knowledge base | PATCH | `/admin/v1/orgs/{org_id}/knowledge/{group_id}` | yes | yes | yes | yes |
| Knowledge base | DELETE | `/admin/v1/orgs/{org_id}/knowledge/{group_id}` | yes | n/a | yes | yes |
| Knowledge base | GET | `/admin/v1/orgs/{org_id}/knowledge/{group_id}/items` | yes | n/a | n/a | yes |
| Knowledge base | POST | `/admin/v1/orgs/{org_id}/knowledge/{group_id}/items` | yes | n/a | yes | yes |
| Knowledge base | GET | `/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}` | yes | n/a | n/a | yes |
| Knowledge base | PATCH | `/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}` | yes | yes | yes | yes |
| Knowledge base | DELETE | `/admin/v1/orgs/{org_id}/knowledge/{group_id}/items/{item_id}` | yes | n/a | yes | yes |
| Base × agent | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/reindex` | yes | n/a | yes | yes |
| Base × agent | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/{group_id}` | yes | n/a | yes | yes |
| Base × agent | DELETE | `/admin/v1/orgs/{org_id}/agents/{agent_id}/knowledge/{group_id}` | yes | n/a | yes | yes |
| Products | GET | `/admin/v1/orgs/{org_id}/products` | yes | n/a | n/a | yes |
| Products | POST | `/admin/v1/orgs/{org_id}/products` | yes | n/a | yes | yes |
| Products | GET | `/admin/v1/orgs/{org_id}/products/{product_id}` | yes | n/a | n/a | yes |
| Products | PATCH | `/admin/v1/orgs/{org_id}/products/{product_id}` | yes | yes | yes | yes |
| Products | DELETE | `/admin/v1/orgs/{org_id}/products/{product_id}` | yes | n/a | yes | yes |
| Backup | GET | `/admin/v1/orgs/{org_id}/backup` | yes | n/a | n/a | yes |
| Backup | POST | `/admin/v1/orgs/{org_id}/backup/import` | yes | n/a | yes | yes |
| Manifests | GET | `/admin/v1/orgs/{org_id}/manifests` | exception: the CLI has no manifest command | n/a | n/a | yes |
| Manifests | GET | `/admin/v1/orgs/{org_id}/manifests/{kind}` | exception: the CLI has no manifest command | n/a | n/a | yes |
| Capabilities | GET | `/admin/v1/orgs/{org_id}/capabilities` | exception: the CLI has no capabilities command | n/a | n/a | yes |
| Contacts | GET | `/admin/v1/orgs/{org_id}/contacts` | exception: the CLI has no contacts read command | n/a | n/a | yes |
| Contacts | GET | `/admin/v1/orgs/{org_id}/contacts/sources` | exception: the CLI has no contacts read command | n/a | n/a | yes |
| Contacts | GET | `/admin/v1/orgs/{org_id}/contacts/{contact_id}` | exception: the CLI has no contacts read command | n/a | n/a | yes |
| Contacts | POST | `/admin/v1/orgs/{org_id}/contacts/sync` | exception: the CLI has no contacts sync command | n/a | n/a | yes |
| Contacts | GET | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/channels` | exception: the CLI has no contacts read command | n/a | n/a | yes |
| Contacts | POST | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/conversations` | exception: the CLI has no new conversation command | n/a | yes | yes |
| Contacts | POST | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/refresh` | exception: the CLI has no contact profile refresh command | n/a | n/a | yes |
| Contacts | GET | `/admin/v1/orgs/{org_id}/contacts/{contact_id}/avatar` | exception: the CLI has no contact avatar command | n/a | n/a | yes |
| Active contact | GET | `/admin/v1/orgs/{org_id}/active-contact/targets` | exception: the CLI has no active contact command | n/a | n/a | yes |
| Active contact | POST | `/admin/v1/orgs/{org_id}/active-contact/check` | exception: the CLI has no active contact command | n/a | n/a | yes |
| Active contact | POST | `/admin/v1/orgs/{org_id}/active-contact` | exception: the CLI has no active contact command | n/a | yes | yes |
| Cluster | POST | `/admin/v1/cluster/reload` | exception: the CLI reads and validates the map (`poph cluster show/check`), but the reload of the live process is HTTP only | n/a | n/a | n/a |
| Instance model | GET | `/admin/v1/instance/model` | exception: the CLI has no instance model command | n/a | n/a | n/a |
| Instance model | PUT | `/admin/v1/instance/model` | exception: the CLI has no instance model command | n/a | yes | n/a |
| Instance model | POST | `/admin/v1/instance/model/test` | exception: the CLI has no instance model command | n/a | yes | n/a |
| Instance update | GET | `/admin/v1/instance/update` | exception: the CLI has no instance update command | n/a | n/a | n/a |
| Integrations | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations` | exception: the CLI has no integration command | n/a | n/a | yes |
| Integrations | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations` | exception: the CLI has no integration command | n/a | yes | yes |
| Integrations | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}` | exception: the CLI has no integration command | n/a | n/a | yes |
| Integrations | PATCH | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}` | exception: the CLI has no integration command | yes | yes | yes |
| Integrations | DELETE | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}` | exception: the CLI has no integration command | n/a | yes | yes |
| Integrations | GET | `/admin/v1/orgs/{org_id}/integrations` | exception: the CLI has no integration command | n/a | n/a | yes |
| Integrations | POST | `/admin/v1/orgs/{org_id}/integrations` | exception: the CLI has no integration command | n/a | yes | yes |
| Integrations | GET | `/admin/v1/orgs/{org_id}/integrations/{integration_id}` | exception: the CLI has no integration command | n/a | n/a | yes |
| Integrations | PATCH | `/admin/v1/orgs/{org_id}/integrations/{integration_id}` | exception: the CLI has no integration command | yes | yes | yes |
| Integrations | DELETE | `/admin/v1/orgs/{org_id}/integrations/{integration_id}` | exception: the CLI has no integration command | n/a | yes | yes |
| WhatsApp integrations | POST | `/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/qrcode` | exception: the CLI has no integration command | yes | yes | yes |
| WhatsApp integrations | GET | `/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/state` | exception: the CLI has no integration command | n/a | n/a | yes |
| WhatsApp integrations | POST | `/admin/v1/orgs/{org_id}/integrations/{integration_id}/whatsapp/disconnect` | exception: the CLI has no integration command | yes | yes | yes |
| WhatsApp integrations | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/qrcode` | exception: the CLI has no integration command | yes | yes | yes |
| WhatsApp integrations | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/state` | exception: the CLI has no integration command | n/a | n/a | yes |
| WhatsApp integrations | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/integrations/{integration_id}/whatsapp/disconnect` | exception: the CLI has no integration command | yes | yes | yes |
| File library | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files` | yes | n/a | n/a | yes |
| File library | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files` | yes | n/a | yes | yes |
| File library | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}` | yes | n/a | n/a | yes |
| File library | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/content` | exception: the CLI reads the local blob (`poph file show` prints the relative path) | n/a | n/a | yes |
| File library | DELETE | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}` | yes | n/a | yes | yes |
| Document fields | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields` | exception: no CLI or MCP command; the Console edits fields, like the authoring routes | n/a | n/a | yes |
| Document fields | PUT | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields` | exception: no CLI or MCP command; the Console edits fields, like the authoring routes | yes | yes | yes |
| Document fields | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields/preview` | exception: no CLI or MCP command; the Console previews fields, like the authoring routes | n/a | n/a | yes |
| Documents | GET | `/admin/v1/orgs/{org_id}/documents` | exception: no CLI or MCP command; the POP Flow service reads it | n/a | n/a | yes |
| Documents | GET | `/admin/v1/orgs/{org_id}/documents/{file_id}` | exception: no CLI or MCP command; the POP Flow service reads it | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations/department-counts` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/operation` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/reactions` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/reopen` | exception: the CLI has no conversation command | yes | yes | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/close` | exception: the CLI has no conversation command | yes | yes | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/transfer` | exception: the CLI has no conversation command | n/a | yes | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/turns` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Test chat | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat` | exception: the CLI has no test chat command | n/a | n/a | yes |
| Test chat | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat` | exception: the CLI has no test chat command | n/a | yes | yes |
| Test chat | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}` | exception: the CLI has no test chat command | n/a | n/a | yes |
| Test chat | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages` | exception: the CLI has no test chat command | n/a | yes | yes |
| Test chat | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/reopen` | exception: the CLI has no test chat command | yes | yes | yes |
| Test chat | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages/{message_id}/attachments/{attachment_id}/content` | exception: the CLI has no test chat command | n/a | n/a | yes |
| Assistant | GET | `/admin/v1/orgs/{org_id}/assistant/threads` | exception: the CLI has no assistant command | n/a | n/a | yes |
| Assistant | POST | `/admin/v1/orgs/{org_id}/assistant/threads` | exception: the CLI has no assistant command | n/a | yes | yes |
| Assistant | GET | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}` | exception: the CLI has no assistant command | n/a | n/a | yes |
| Assistant | PATCH | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}` | exception: the CLI has no assistant command | yes | yes | yes |
| Assistant | DELETE | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}` | exception: the CLI has no assistant command | n/a | yes | yes |
| Assistant | POST | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/messages` | exception: the CLI has no assistant command | n/a | yes | yes |
| Assistant | POST | `/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/cancel` | exception: the CLI has no assistant command | n/a | yes | yes |
| Assistant | POST | `/admin/v1/orgs/{org_id}/assistant/turns/{turn_id}/ui-results` | exception: the CLI has no assistant command | n/a | yes | yes |
| Assistant tray | GET | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray` | exception: the CLI has no assistant command | n/a | n/a | yes |
| Assistant tray | POST | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray` | exception: the CLI has no assistant command | n/a | yes | yes |
| Assistant tray | DELETE | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/{item_id}` | exception: the CLI has no assistant command | n/a | yes | yes |
| Assistant tray | POST | `/admin/v1/orgs/{org_id}/assistant/threads/{thread_id}/tray/approve` | exception: the CLI has no assistant command | n/a | yes | yes |
| Matrix module | GET | `/admin/v1/orgs/{org_id}/matrix` | yes | n/a | n/a | yes |
| Matrix module | PUT | `/admin/v1/orgs/{org_id}/matrix` | yes | yes | yes | yes |
| Matrix spaces | GET | `/admin/v1/orgs/{org_id}/matrix/spaces` | yes | n/a | n/a | yes |
| Matrix spaces | PUT | `/admin/v1/orgs/{org_id}/matrix/spaces` | yes | n/a | yes | yes |
| Matrix spaces | DELETE | `/admin/v1/orgs/{org_id}/matrix/spaces/{department_id}` | yes | n/a | yes | yes |
| Flows (script) | POST | `/admin/v1/orgs/{org_id}/flows/validate` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flows (script) | POST | `/admin/v1/orgs/{org_id}/flows/format` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flows (authoring) | POST | `/admin/v1/orgs/{org_id}/flows/authoring/project` | exception: only the POP Flow editor calls it (PF-01) | n/a | n/a | yes |
| Flows (authoring) | POST | `/admin/v1/orgs/{org_id}/flows/authoring/lower` | exception: only the POP Flow editor calls it (PF-05) | n/a | n/a | yes |
| Flows (authoring) | POST | `/admin/v1/orgs/{org_id}/flows/authoring/simulate` | exception: only the POP Flow editor calls it (PF-13) | n/a | n/a | yes |
| Flows | GET | `/admin/v1/orgs/{org_id}/flows` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flows | POST | `/admin/v1/orgs/{org_id}/flows` | exception: CLI comes in FX-31 | n/a | yes | yes |
| Flows | GET | `/admin/v1/orgs/{org_id}/flows/{flow_id}` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flows | PATCH | `/admin/v1/orgs/{org_id}/flows/{flow_id}` | exception: CLI comes in FX-31 | yes | yes | yes |
| Flows | DELETE | `/admin/v1/orgs/{org_id}/flows/{flow_id}` | exception: CLI comes in FX-31 | n/a | yes | yes |
| Flow revisions | POST | `/admin/v1/orgs/{org_id}/flows/{flow_id}/publish` | exception: CLI comes in FX-31 | yes | yes | yes |
| Flow revisions | GET | `/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flow revisions | GET | `/admin/v1/orgs/{org_id}/flows/{flow_id}/revisions/{number}` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flow revisions | GET | `/admin/v1/orgs/{org_id}/flows/{flow_id}/diff` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flow revisions | GET | `/admin/v1/orgs/{org_id}/flows/{flow_id}/preview` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Flow runs | GET | `/admin/v1/orgs/{org_id}/flows/{flow_id}/runs` | exception: authored API only; no CLI equivalent | n/a | n/a | yes |
| Flow runs | GET | `/admin/v1/orgs/{org_id}/flows/{flow_id}/runs/{run_id}` | exception: authored API only; no CLI equivalent | n/a | n/a | yes |
| Flow publications | POST | `/admin/v1/orgs/{org_id}/flow-publications` | exception: authored API only; the CLI publishes through `poph flow publish` | yes | yes | yes |
| Flow publications | GET | `/admin/v1/orgs/{org_id}/flow-publications/{operation_id}` | exception: authored API only; the CLI reads revisions through `poph flow show` | n/a | n/a | yes |
| Flow publications | PATCH | `/admin/v1/orgs/{org_id}/flow-publications/status/{flow_id}` | exception: authored API only; the CLI changes the status through `poph flow` | yes | yes | yes |
| Cases | GET | `/admin/v1/orgs/{org_id}/cases` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Cases | GET | `/admin/v1/orgs/{org_id}/cases/{case_id}` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Cases | GET | `/admin/v1/orgs/{org_id}/cases/{case_id}/events` | exception: CLI comes in FX-31 | n/a | n/a | yes |
| Cases | POST | `/admin/v1/orgs/{org_id}/cases/{case_id}/close` | exception: CLI comes in FX-31 | yes | yes | yes |
| Flow executions | POST | `/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs` | exception: CLI comes in FX-31 | yes | yes | yes |
| Flow executions | POST | `/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/actions` | exception: CLI comes in FX-31 | yes | yes | yes |
| Flow executions | POST | `/admin/v1/orgs/{org_id}/cases/{case_id}/flow-runs/{run_id}/abandon` | exception: CLI comes in FX-31 | yes | yes | yes |
| Conversation analytics | GET | `/admin/v1/orgs/{org_id}/analytics/conversations` | exception: no equivalent in the CLI | n/a | n/a | yes |
| SLA analytics | GET | `/admin/v1/orgs/{org_id}/analytics/sla` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Token usage | GET | `/admin/v1/orgs/{org_id}/usage/tokens` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Service desk (summary) | GET | `/admin/v1/orgs/{org_id}/analytics/operational-summary` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Site conversations | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/site-conversations` | exception: no equivalent in the CLI | n/a | yes | yes |
| Site conversations | GET | `/admin/v1/orgs/{org_id}/site-conversations/{id}/messages` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Site conversations | POST | `/admin/v1/orgs/{org_id}/site-conversations/{id}/messages` | exception: no equivalent in the CLI | n/a | yes | yes |
| Site conversations | GET | `/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Site conversations | POST | `/admin/v1/orgs/{org_id}/site-conversations/{id}/turns/{turn_id}/cancel` | exception: no equivalent in the CLI | n/a | yes | yes |
| Site conversations | GET | `/admin/v1/orgs/{org_id}/site-conversations/{id}/events` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Site conversations | GET | `/admin/v1/orgs/{org_id}/site-conversations/{id}/events/stream` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Adapter conversations | POST | `/admin/v1/orgs/{org_id}/agents/{agent_id}/adapter-conversations` | exception: no equivalent in the CLI | n/a | yes | yes |
| Adapter conversations | GET | `/admin/v1/orgs/{org_id}/adapter-conversations/{id}` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Adapter conversations | POST | `/admin/v1/orgs/{org_id}/adapter-conversations/{id}/messages` | exception: no equivalent in the CLI | n/a | yes | yes |
| Adapter conversations | GET | `/admin/v1/orgs/{org_id}/adapter-conversations/{id}/messages` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Adapter conversations | POST | `/admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns` | exception: no equivalent in the CLI | n/a | yes | yes |
| Adapter conversations | GET | `/admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns/{turn_id}` | exception: no equivalent in the CLI | n/a | n/a | yes |
| Adapter conversations | POST | `/admin/v1/orgs/{org_id}/adapter-conversations/{id}/turns/{turn_id}/cancel` | exception: no equivalent in the CLI | n/a | yes | yes |
| Adapter conversations | GET | `/admin/v1/orgs/{org_id}/adapter-conversations/{id}/events` | exception: no CLI equivalent | n/a | n/a | yes |
| Adapter conversations | GET | `/admin/v1/orgs/{org_id}/agents/{agent_id}/adapter-conversations/{id}/events` | exception: no CLI equivalent | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/attachments/{attachment_id}` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | GET | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/avatar` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages` | exception: the CLI has no conversation command | n/a | yes | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/files` | exception: the CLI has no conversation command | n/a | yes | yes |
| Conversations | PUT | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages/{message_id}/reaction` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | DELETE | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages/{message_id}/reaction` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/takeover` | exception: the CLI has no conversation command | n/a | yes | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/handback` | exception: the CLI has no conversation command | n/a | yes | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/read` | exception: the CLI has no conversation command | n/a | n/a | yes |
| Conversations | POST | `/admin/v1/orgs/{org_id}/conversations/{conversation_id}/assign` | exception: the CLI has no conversation command | n/a | yes | yes |
| Members | GET | `/admin/v1/orgs/{org_id}/members` | exception: the CLI has no member command | n/a | n/a | yes |
| Members | PUT | `/admin/v1/orgs/{org_id}/departments/{department_id}/members` | exception: the CLI has no member command | n/a | yes | yes |
| Department invites | GET | `/admin/v1/orgs/{org_id}/department-invites` | exception: the CLI has no invite command | n/a | n/a | yes |
| Department invites | GET | `/admin/v1/orgs/{org_id}/departments/{department_id}/invites` | exception: the CLI has no invite command | n/a | n/a | yes |
| Department invites | POST | `/admin/v1/orgs/{org_id}/departments/{department_id}/invites` | exception: the CLI has no invite command | n/a | yes | yes |
| Department invites | POST | `/admin/v1/orgs/{org_id}/department-invites/{invite_id}/accept` | exception: the CLI has no invite command | n/a | yes | yes |
| Department invites | POST | `/admin/v1/orgs/{org_id}/department-invites/{invite_id}/decline` | exception: the CLI has no invite command | n/a | yes | yes |
| Department invites | DELETE | `/admin/v1/orgs/{org_id}/departments/{department_id}/invites/{invite_id}` | exception: the CLI has no invite command | n/a | yes | yes |
| Internal conversations | POST | `/admin/v1/orgs/{org_id}/internal-conversations` | exception: the CLI has no internal chat command | n/a | yes | yes |
| Internal conversations | GET | `/admin/v1/orgs/{org_id}/internal-conversations` | exception: the CLI has no internal chat command | n/a | n/a | yes |
| Internal conversations | GET | `/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/messages` | exception: the CLI has no internal chat command | n/a | n/a | yes |
| Internal conversations | POST | `/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/messages` | exception: the CLI has no internal chat command | n/a | yes | yes |
| Internal conversations | POST | `/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/files` | exception: the CLI has no internal chat command | n/a | yes | yes |
| Internal conversations | POST | `/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/read` | exception: the CLI has no internal chat command | n/a | n/a | yes |
| Internal conversations | POST | `/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/participants` | exception: the CLI has no internal chat command | n/a | yes | yes |
| Internal conversations | DELETE | `/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/participants/{actor_id}` | exception: the CLI has no internal chat command | n/a | yes | yes |
| Internal conversations | POST | `/admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/leave` | exception: the CLI has no internal chat command | n/a | yes | yes |
| Organization events | GET | `/admin/v1/orgs/{org_id}/events` | exception: the CLI has no event feed | n/a | n/a | yes |
| Organization events | GET | `/admin/v1/orgs/{org_id}/events/page` | exception: the CLI has no event feed | n/a | n/a | yes |
| Web Push | GET | `/admin/v1/orgs/{org_id}/notifications/events/{seq}` | exception: the CLI has no notification command | n/a | n/a | yes |
| Web Push | GET | `/admin/v1/orgs/{org_id}/push/key` | exception: the CLI has no push command | n/a | n/a | yes |
| Web Push | POST | `/admin/v1/orgs/{org_id}/push/subscriptions` | exception: the CLI has no push command | n/a | n/a | yes |
| Web Push | POST | `/admin/v1/orgs/{org_id}/push/subscriptions/lookup` | exception: the CLI has no push command | n/a | n/a | yes |
| Web Push | POST | `/admin/v1/orgs/{org_id}/push/subscriptions/remove` | exception: the CLI has no push command | n/a | n/a | yes |
| Web Push | POST | `/admin/v1/orgs/{org_id}/push/test` | exception: the CLI has no push command | n/a | n/a | yes |
| Web Push | DELETE | `/admin/v1/orgs/{org_id}/push/subscriptions/{subscription_id}` | exception: the CLI has no push command | n/a | n/a | yes |
| Console runtime configuration | GET | `/admin/v1/ui-config` | exception: the CLI has no equivalent | n/a | n/a | n/a |

## Closing a conversation

`POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/close` closes the conversation. It requires
`If-Match` with the current version of the conversation. There is no button for it in the Console yet.

| Situation | Response | Effect |
| --- | --- | --- |
| without a token | `401` | nothing changes |
| token of another org | `403` | nothing changes |
| without `If-Match` | `428` | nothing changes |
| conversation does not exist in the org | `404` | nothing changes |
| `If-Match` different from the current version | `412` | nothing changes, nothing is audited |
| conversation is already `closed` (with the current version) | `409` | nothing changes, nothing is audited |
| success | `200` | status `closed`, version +1, audit `close` |

With an old version on a conversation that has already been closed, the response is `412`. After updating the
version, the same call starts answering `409`.

The `close` audit records the token that closed it as the actor (`actor_kind = admin_token`). Closing does not
delete the history: messages, turns and the output queue stay as they were. The customer's next message opens a
new conversation (see `docs/concepts/input-and-output.md`, section 4).

Proofs: `close_conversation_returns_expected_statuses_and_audits_once` (the six statuses, audit, version) and
`message_after_closure_opens_new_conversation` in `crates/poph-server/tests/api.rs`.

## Transferring a conversation to another department

`POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/transfer` marks the conversation as `transferred`
and, when `department_id` comes in the body, swaps its target department. It is the route `pop-api` uses to
transfer a live conversation: before it, only the agent or a flow could transfer, from inside the turn.

Body: `{"department_id": "<uuid of the department>", "reason": "<reason>", "expected_version": 3}`.
`department_id` is optional (without it, only the situation changes); `reason` is required and cannot be empty;
`expected_version` is optional and may also come in `If-Match`. Any identity with write authority may transfer a
company conversation outside a member-owned channel to any department of the organization; a personal
conversation is refused (`404` to another actor, `409` to its owner) and a member-line conversation keeps its
channel-owner/assignee privacy rule (`404` to another operator).

| Situation | Response | Effect |
| --- | --- | --- |
| without a token | `401` | nothing changes |
| token of another org | `403` | nothing changes |
| conversation does not exist in the org | `404` | nothing changes |
| department does not exist in the org | `404` | nothing changes |
| body that is not a JSON object | `400` `invalid_request` | nothing changes |
| `reason` missing or empty, malformed `department_id` | `400` `validation_error` | nothing changes |
| `closed` conversation | `409` `conversation_closed` | nothing changes, nothing is audited |
| viewer or read-level token | `403` `forbidden` | nothing changes |
| stale `expected_version` or `If-Match` | `409` `conversation_changed` | nothing changes; details carry `expected_version`, `current_version` and `existing` |
| success | `200` | status `transferred`, target department recorded, version +1, audit `transfer` |

The route does not require `If-Match`; when the caller sends it or `expected_version`, a different current
version refuses with `409 conversation_changed` and writes nothing. Two concurrent transfers with the same
expected version let one win and refuse the other with `409`. The `transfer` audit records the token as the
actor and the detail `{"reason": ..., "actor": "administrador", "department_id": ...}`.

Whoever moves the Matrix room is the state loop: in the next cycle, the conversation that changed department
receives a notice and an `m.space.child` in the space of the new department (the same path as the agent that
transfers inside the turn — proofs in `crates/poph-server/tests/matrix_state.rs`).

Proofs: `conversations_transfer.rs` (`transfer_marks_conversation_and_audits_reason`,
`transfer_refuses_closed_conversation_from_other_org_and_invalid_body`) and, in the repository,
`transfer_administrativa_*` in `crates/poph-store/tests/transfer.rs`.

Any identity with write authority may also **take over** a company conversation by opening it through
active contact (`POST …/active-contact` with `existing: "reopen"` and the preview's `expected_version`):
a version that no longer matches answers `409 conversation_changed` with the current `existing` and writes
nothing. Personal conversations are outside transfer and takeover alike: another actor receives `404` and
the owner receives `409`.

## Reopening a conversation

`POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/reopen` keeps reopening a `transferred`
conversation (`200`). What changed: **a `closed` conversation does not reopen**.

| Situation | Response | Effect |
| --- | --- | --- |
| `If-Match` different from the current version | `412` | nothing changes |
| `transferred` conversation (current version) | `200` | status `open`, version +1, audit `reopen` |
| `closed` conversation (current version) | `409` `conversation_closed` | nothing changes, nothing is audited |

The `409` comes before any write and also applies to the `reopen` of the test chat. The path for the customer to be
served again is their new message. This refusal is about the manual route only: the customer's next message
follows the intake routing of [`input-and-output.md`](../concepts/input-and-output.md) §9, which can reopen
the same conversation (and its Case) on the eligible paths described there. The same applies to the generic
situation `PATCH` when it would try to return a `closed` conversation to `open`.

Proofs: `reopen_closed_conversation_returns_conflict` in `crates/poph-server/tests/api.rs` and
`reopening_closed_conversation_is_refused_and_transferred_keeps_reopening` in
`crates/poph-store/tests/cases_invariant.rs`.

## Case of the service

Every new conversation gets a **Case** in the same write that creates it, and closing the conversation closes the
Case with it (tables `cases` and `case_events`, `docs/reference/data.md`). There is no Case route yet: the read and
attendant action routes are FX-29 and FX-30.

## Conversation data for Element

The four endpoints that return a conversation, `GET …/conversations` (list),
`GET …/conversations/{conversation_id}`, `POST …/close` and `POST …/reopen`, bring three more fields.
No field that already existed changed name or type.

| Field | Type | What it is |
| --- | --- | --- |
| `client_name` | text or `null` | Customer name on WhatsApp (the last `pushName` received). `null` when it has not arrived yet or arrived empty. |
| `agent_id` | text or `null` | Id of the agent that serves the conversation; `null` when the channel has no assistant and the org anchor is hidden. |
| `agent_name` | text or `null` | Name of the agent that serves the conversation. `null` if the agent no longer exists or when the channel has no assistant. |
| `agent_avatar_version` | text or `null` | Avatar version of the agent; `null` when the channel has no assistant. |
| `agent_avatar_border_color` | text or `null` | Avatar border colour of the agent; `null` when the channel has no assistant. |
| `matrix_room_id` | text or `null` | Id of the Matrix room of the conversation (`!…:server`). It only comes out when the room is `ready` **and** the Matrix module is on in the org. |
| `channel_owner_actor_id` | text or `null` | `integrations.owner_actor_id` of the channel the conversation belongs to; `null` when the conversation has no integration or the channel has no member owner. |

Rules of `matrix_room_id`:

- `null` when the room is still being created (`creating`), when the conversation has no room, and when the module
  is off in the org (the same `enabled` that `GET …/matrix` shows).
- Turning the module off does not delete the room in Synapse: it only stops showing the id in this API. Turning it
  back on returns the id without creating a new room.
- A conversation from another org remains `404`, and its name and room do not come out in any response.

Reading: the list fetches the agent names and the rooms of the whole page in single queries, and not one per
conversation. A page of 2 conversations and one of 30 spend the same number of database reads (measured: 8 in both
cases, in `crates/poph-server/tests/conversations_element.rs`). `limit` and `cursor` stay as before.

## Conversation listing: filters and order by activity

`GET …/conversations` accepts more parameters. Without them, the response is the usual one.

| Parameter | Values | Effect |
| --- | --- | --- |
| `external_peer` | identifier of the customer in the channel (on WhatsApp, the number) | only the conversations of that customer, inside the org. Leading and trailing spaces are removed. Empty returns `400`. |
| `status` | `open`, `transferred` or `closed` | only the conversations in that situation. Another value returns `400`. |
| `sort` | `recent` | orders by the most recent activity (last message; without a message, the creation date), most recent first. Tie: greater id first. |
| `last_activity_before` | instant in milliseconds since 1970 | only the conversations whose last activity is **before** that instant. It is the cut that finds a stalled conversation; a value that is not an integer returns `400`. |
| `line` | `company` or `personal` | `company` selects the conversations whose `personal_owner_id` is null; `personal` selects the conversations whose `personal_owner_id` is set. Absent lists both. Another value returns `400` with `line` in the error details. Applies to the `counts` object too. |
| `line_owner` | `me` (only with `line=personal`) | only the personal conversations whose `personal_owner_id` is the caller. Sent without `line=personal`, or with another value, returns `400` with `line_owner` in the error details. |

Rules:

- The filters combine (both have to hold). The list is always of the token's org: a conversation from another org
  does not appear in any filter.
- Every list item and every conversation detail carries `personal` (boolean): `true` exactly when
  `personal_owner_id` is set. Another person's personal conversation never appears in either, whatever the
  caller's role.
- Without `sort`: order of ascending id, with `limit` and `cursor` as before. A `limit` outside 1 to 200 is
  adjusted, not refused.
- With `sort=recent`: `limit` (default 50, from 1 to 200) and `cursor` paginate by the same order, a keyset on
  activity and id. `next_cursor` is an opaque cursor for the next page and comes out `null` when there are no more
  rows; an empty `cursor` is the same as not sending it. An invalid `cursor` or a `limit` outside the range returns
  `400`. The `counts` object is the same on every page.
- The `400` errors bring a short message and do not repeat the value that was received.
- The `client_identifier` of the Matrix room is the `external_peer` without leading or trailing spaces, or the id of
  the conversation when `external_peer` is empty. To find the history of a customer from the room, use that same
  value as `external_peer`. A conversation without `external_peer` does not appear in a filter by customer, because
  the conversation id is not a customer.

Examples:

```
GET …/conversations?external_peer=5511999999999&status=open
GET …/conversations?sort=recent&limit=20
GET …/conversations?status=open&sort=recent&limit=100&last_activity_before=1764000000000
```

`last_activity_before` combined with `status=open` and `sort=recent` is what the inactivity worker of `pop-api` uses
to find a live stalled conversation and close it (the cut itself belongs to `pop-api`, which decides how long
inactivity is).

Tests: `crates/poph-server/tests/conversations_filters.rs` (filters, order, `limit`, cursor and invalid
values), `crates/poph-server/tests/conversations_inbox.rs` (recent cursor pages), `crates/poph-server/tests/conversations_transfer.rs` (cut by last activity) and
`crates/poph-store/tests/conversation_filters.rs` (query plan and identifier). The index that sustains the filter by
customer is in `docs/reference/data.md`, section 4 (migration `0015`).

## Inbox: human messaging, assignment and events

The Inbox lets a person answer a conversation without Matrix. The actor is `user:<sub>` from the external identity
(D-33); the administrative token keeps its own actor id. The visibility and the authority rules are in
[`inbox.md`](../concepts/inbox.md) §1–2; the schema is in [`data.md`](data.md) §4.

### Human answer

| Method | Route | What it does |
| --- | --- | --- |
| POST | `…/conversations/{conversation_id}/messages` | body `{text, client_message_id, attachment_ids?, author_name?}`; `201` stores the message and the outbox item, `200` is an identical repetition of `client_message_id`, `409` is another content for the same key (`idempotency_conflict`) or a conversation closed and not reopenable (`conversation_closed`) |
| POST | `…/conversations/{conversation_id}/files` | `multipart/form-data` with `file` (exactly one), `client_message_id` (1 to 128 characters) and optional `caption` (up to 1024 characters); WhatsApp only; one file per message |

The first human answer moves the conversation to `transferred`, assigns it to the actor and pauses the agent (a
later answer keeps an existing assignee). The outbox item carries
`**[Name]**:` in front of the text, the same prefix the Matrix delivery path applies; the raw text stays in
`messages.text`. The name is `author_name` when sent, otherwise the actor's display name, cut at 100 characters.
`text` is limited to 16 KiB, `client_message_id` to 128 characters and `attachment_ids` to 10 items. The response
brings `message`, `outbox`, `conversation`, `transferred`, `repeated` and `reopened`.

A human message on a `closed` conversation whose channel is in `AUTO_REOPEN_CHANNELS` (`whatsapp`, `site`, `test`)
reopens it in the same write: the conversation comes back `transferred` with the sender as assignee, the Case
reopens, and the response answers `201` with `reopened: true` (`false` in every other case, including an identical
repetition). A closed conversation on any other channel (`internal`, `assistant` or a non-eligible channel) still
answers `409 conversation_closed` and writes nothing. The rules do not change with the caller: a viewer is refused
with `403` before anything is written, an operator that cannot see the conversation receives `404`, and an org
token reopens assigned to the token id.

**File upload.** `POST …/conversations/{conversation_id}/files` keeps the authorization, visibility, `If-Match`,
closed-conversation and takeover rules of `POST …/messages`, and only accepts a conversation with
`channel = whatsapp` (another channel answers `409 files_not_supported`). It streams the multipart file to a
temporary file on disk while receiving it, never holding the whole body in memory, and validates the real streamed
bytes against `[media] max_file_bytes` (exactly the limit passes; `limit + 1` answers `413 file_too_large` with
`details.limit_bytes`). The accepted types are images (JPEG, PNG, WebP, GIF), PDF, Office (DOC, DOCX, XLS, XLSX,
PPT, PPTX), OpenDocument (ODT, ODS, ODP), text formats (TXT, MD, CSV, TSV, JSON, XML, YAML, LOG, ICS, VCF, HTML,
RTF), audio (MP3, M4A, AAC, AMR, OGG/Opus, WAV, FLAC, AIFF) and video; executables, scripts, SVG, archives and a
content that does not match the extension answer `415 file_type_not_accepted`. A missing or empty `file`, a
missing or invalid `client_message_id` or a caption above 1024 characters is `400`; a viewer is `403`; a
conversation outside the org or visibility is `404`; a closed conversation that is not reopenable or an identical
key with another content is `409` (`conversation_closed`, `idempotency_conflict`). A closed WhatsApp conversation
reopens to the sender, as in `POST …/messages`. The response has the same shape as `POST …/messages` with `201`
(or `200` and `repeated: true` for an identical repetition), including `reopened: true` when the upload reopened
the conversation; the stored attachment carries `stored_at`, and a `file` outbox item delivers the bytes through
the channel with the caption. When the media store is unavailable it answers `503 storage_unavailable` and records
nothing. The bytes stay in the local copy and, when `[media] backend = "s3"`, are streamed to the bucket from the
stored file.

### Assignment and read markers

| Method | Route | What it does |
| --- | --- | --- |
| POST | `…/conversations/{conversation_id}/takeover` | `open` → `transferred` with the actor as assignee; audit `takeover` |
| POST | `…/conversations/{conversation_id}/handback` | `transferred` → `open`, assignee cleared; audit `handback` |
| POST | `…/conversations/{conversation_id}/assign` | body `{actor_id}` or `{actor_id: null}`; manager assigns anyone, operator self-assigns in the department or releases their own conversation, viewer is `403`; audit `assign` |
| POST | `…/conversations/{conversation_id}/read` | body `{last_read_message_id}` or empty; personal marker per actor; empty body stores the newest message id, the marker only moves forward and `read.updated` is written only when it moves |

Each item of `GET …/conversations` and `GET …/conversations/{conversation_id}` also carries `unread`
(number of messages by other actors after the caller's marker) and `last_read_message_id` (the caller's marker or
`null`); the fields are additive and do not change the OpenAPI schema. A legacy marker with a null id counts as
read up to its `updated_at`.

A closed conversation answers `409 conversation_closed` on the four routes (a human message or file is the
exception above: on an eligible channel it reopens instead). An operator that cannot see the
conversation receives `404`. `GET /conversations` accepts `assignee` (actor id or `me`), `unassigned`, `department`,
`channel`, `unread`, `queue` (`transferred`, unassigned, with a department) and `q` (client name, phone or summary),
besides the filters of RP-02.

### Message reactions

WhatsApp reactions ride on the message reads and events of this section. Each item of
`GET …/conversations/{conversation_id}/messages` also carries three fields:

```json
{"reactions":[{"emoji":"👍","count":2,"reactors":[{"kind":"account","name":null,"participant_number":null,"operator_actor_id":"user:…","operator_name":"Operator One"},{"kind":"contact","name":"Carol Contact","participant_number":null,"operator_actor_id":null,"operator_name":null}]}],"reactions_revision":3,"can_react":true}
```

| Field | What it is |
|---|---|
| `reactions` | one group per emoji: `count` is the number of reactors, and each reactor carries `kind` (`account`, `contact` or `participant`), the display `name` (contact push name or participant name, `null` for the account), `participant_number` for a participant without a name, and `operator_actor_id`/`operator_name` for an account reaction made in the Console. No phone number or JID is exposed. |
| `reactions_revision` | monotonic per message; it changes only when the visible aggregate changes. |
| `can_react` | true when the message has a WhatsApp identification, the caller may write, the conversation is not closed and its channel is `whatsapp`; a read-level caller always reads `false`. |

| Method | Route | What it does |
| --- | --- | --- |
| PUT | `…/conversations/{conversation_id}/messages/{message_id}/reaction` | body `{"emoji":"…"}`; sets the account reaction through Evolution and persists only on confirmation; setting the current emoji again is a no-op |
| DELETE | `…/conversations/{conversation_id}/messages/{message_id}/reaction` | removes the account reaction through Evolution |
| GET | `…/conversations/{conversation_id}/reactions?message_ids=<id>,<id>` | the same three fields per requested message, at most 100 ids, only ids of this conversation |

PUT and DELETE answer `200` with `{message_id, revision, can_react, reactions}`. The emoji is exactly one
grapheme cluster of at most 64 bytes. Errors: `400 invalid_emoji`, `403` for a read-level caller, `404` when the
conversation or message is not visible, `409` with `conversation_closed`, `reaction_unavailable` or
`channel_disconnected`, `502 channel_send_failed` when Evolution refuses, and `504 channel_outcome_unknown` when
the send result is not known (the chat is marked for reconciliation). Nothing is persisted on a failed send.

The batch read and the message list share the visibility of the conversation: an operator outside the
department who is not the assignee receives `404` for both. The `message.reactions` event carries only
`{conversation_id, message_id, revision}`, always with a non-null conversation, and is written only when the
visible aggregate or `can_react` changes; it contains no emoji, name or JID, and the feed filter of §2 of
[`inbox.md`](../concepts/inbox.md) decides who receives it. A reaction never changes `last_message_at`, the
unread counters or the list order, and never creates a turn. Ingress, ordering and reconciliation are in
[`whatsapp-evolution.md`](../guides/whatsapp-evolution.md#incoming-messages-webhook-hr-26b).

Tests: `crates/poph-server/tests/conversation_reactions.rs`, `crates/poph-server/tests/webhook_reactions.rs` and
`crates/poph-server/tests/org_events.rs`.

### Contact avatars

Conversation list and detail items add two flat fields:

| Field | Content |
|---|---|
| `avatar_version` | opaque version (first 16 hex of the stored image sha256) of the WhatsApp contact or group picture, or `null` |
| `account_avatar_version` | opaque version of the WhatsApp connected account picture, or `null` |

Both are `null` for non-WhatsApp conversations, missing or absent pictures and hard-expired entries (day 20). The
fields do not change the OpenAPI schema. `GET` on list/detail requests refreshes (non-blocking, at most 50 keys per
response) for visible WhatsApp items that are missing, soft-stale or expired and not in failure backoff.

`GET /admin/v1/orgs/{org_id}/conversations/{conversation_id}/avatar?kind=contact|account&v=<version>` serves the
picture bytes. `kind` defaults to `contact`; any other value is `400`. The route uses the same authentication,
organization, department/assignee visibility and read level as the message list. A foreign organization token,
invisible conversation, non-WhatsApp conversation or foreign/non-WhatsApp integration answers `404` (`not_found`);
a missing, absent or expired picture answers `404` with code `avatar_unavailable` and requests a refresh. A matching
`If-None-Match` answers `304` with an empty body. `200` carries the detected image bytes and these headers:

| Header | Value |
|---|---|
| `Content-Type` | detected `image/jpeg`, `image/png` or `image/webp` (never the CDN header) |
| `Cache-Control` | `private, max-age=<min(remaining validity, 86400)>`; `0` when under one second remains; never past hard expiry |
| `ETag` | `"<version>"` |
| `Vary` | `Authorization` |
| `X-Content-Type-Options` | `nosniff` |
| `Content-Security-Policy` | `default-src 'none'; sandbox` |
| `Cross-Origin-Resource-Policy` | `same-origin` |
| `Content-Disposition` | `inline; filename="avatar"` |

The event `conversation.avatar` has payload `{"kind":"contact","version":"…"}` (or `"version":null` when the
picture was replaced by absent): only those two keys, never a number, JID, URL, name or hash tied to a contact. It is
written in the same transaction as a visible contact version change (new, changed or replaced by absent) for every
open or transferred conversation of that key updated in the last 30 days (at most 5). An account picture change and
time-based expiry emit no event. The feed applies the visibility filter of
[`inbox.md`](../concepts/inbox.md) §2, so an operator outside the department and not assigned receives neither the
picture nor the event; another organization is `403` on the events route.

The Console CSP is `img-src 'self' data: blob: https:` and `media-src 'self' blob:` (only `blob:` added for each
media kind); the browser fetches the route with the bearer token and renders `blob:` URLs. Counters in `/metrics`: `poph_avatars_refresh_ready_total`,
`poph_avatars_refresh_same_total`, `poph_avatars_refresh_absent_total`, `poph_avatars_refresh_failed_total`,
`poph_avatars_refresh_skipped_total`, `poph_avatars_cdn_downloads_total`, `poph_avatars_route_200_total`,
`poph_avatars_route_304_total`, `poph_avatars_route_404_total`, `poph_avatars_route_other_total`,
`poph_avatars_queue_drops_total`, `poph_avatars_evictions_total`, the gauge `poph_avatars_stored_bytes`, and the
Evolution operation counters `poph_calls_evolution_find_contact_picture_total` and
`poph_calls_evolution_profile_picture_url_total` (one per HTTP attempt, alongside `poph_calls_evolution_total`).
Behavior, defaults, failures and the 14/20-day windows are in
[`whatsapp-evolution.md`](../guides/whatsapp-evolution.md#contact-and-account-avatars) and
[`configuration.md`](configuration.md#contact-avatars).

### Contacts

Channel contact lists, the org contact list, their details, synchronization and starting a conversation. The domain
rules are in [`contacts.md`](../concepts/contacts.md); this section is the wire contract. `GET` routes never call the
integration: only `sync`, `refresh` and starting a conversation have external effects. All eight operations are
excluded from MCP (personal data, see [`mcp.md`](mcp.md)).

Visibility follows the contact rules: a company channel is visible by department (or to manager/admin/reader), a
personal line only to its owner, and the org list to whoever sees at least one origin channel. An invisible contact,
channel or picture answers `404` (`not_found`), identical to a nonexistent one; a reader attempting `sync`,
`refresh` or a new conversation answers `403`.

| Route | Parameters | Response |
|---|---|---|
| `GET /admin/v1/orgs/{org_id}/contacts` | `integration_id` (absent = the org list), `q` (search, 1–100 chars after trimming; `%` and `_` are literal), `offset`, `limit` (default 100, maximum 200) | `{items, total, letters, sync}`; item `{id, name, letter, phone, avatar_version, origins: [{integration_id, label, kind}], last_contact_at}`; `letters: [{letter, count, offset}]` computed with the same visibility filter; `sync` is `null` on the org list and `{state, last_completed_at, total, hidden, error_code}` on a channel list, with `state` in `never`, `syncing`, `ok`, `error`, `paused` |
| `GET /admin/v1/orgs/{org_id}/contacts/sources` | — | `{items: [{integration_id, label, kind, primary_identifier, owner_kind, owner_display_name, personal, status, connection_state}]}`: the visible channels that declare the `contacts` capability (the org itself is not a source; clients prepend it) |
| `GET /admin/v1/orgs/{org_id}/contacts/{contact_id}` | — | Detail by an id a list returned: `{id, name, letter, phone, avatar_version, integration_id, origins: [{integration_id, label, kind, name, first_contact_at, last_contact_at}], first_contact_at, last_contact_at, updated_at, details, details_at, conversations}`. `details` is the stored versioned JSON or `null`; `conversations` holds up to five recent conversations the caller may see (`{id, channel, integration_id, status, last_message_at, created_at}`), never another person's personal conversation, and origins of invisible channels are omitted |
| `POST /admin/v1/orgs/{org_id}/contacts/sync` | body `{integration_id}` | `202` `{requested: true}`; the sync itself runs in the background worker. Reader `403`; invisible channel `404` |
| `GET /admin/v1/orgs/{org_id}/contacts/{contact_id}/channels` | — | `{items: [{integration_id, label, kind, primary_identifier, owner_kind, owner_display_name, personal, status, connection_state, available, open_conversation_id, reason}]}`: compatible channels that can reach the contact, disconnected or incompatible ones with `available: false` and a `reason`; `open_conversation_id` is set only when that open conversation is visible to the caller. Listing a channel here never sends anything |
| `POST /admin/v1/orgs/{org_id}/contacts/{contact_id}/conversations` | body `{integration_id, text, client_message_id}` | `201` on creation, `200` on an identical repetition: `{conversation_id, message_id}`. Errors: `409 conversation_exists` (with `conversation_id` only when visible), `409 channel_disconnected`, `409 not_on_channel` (the peer check found no account), `409 not_compatible`, `409 idempotency_conflict` (same `client_message_id`, different content), `503 channel_check_failed` (the peer check itself failed); on any error nothing is created |
| `POST /admin/v1/orgs/{org_id}/contacts/{contact_id}/refresh` | — | Refreshes the stored profile details from the visible connected channel and answers the detail. Data younger than 30 days is kept without an upstream call; the limits are 6 refreshes per minute and 200 per day per channel, and at the limit the stored detail is answered unchanged |
| `GET /admin/v1/orgs/{org_id}/contacts/{contact_id}/avatar` | — | Picture bytes with the same headers and caching as the conversation avatar route, for a contact without a conversation too. An invisible contact answers `404 not_found`; a visible contact with no stored picture answers `404 avatar_unavailable` (and requests a refresh) |

Both channel lists include three optional, nullable fields on visible channels. For WhatsApp, `primary_identifier`
contains the digits of the last known server-managed line phone, even while disconnected. Other channel kinds
and unknown numbers return `null`. The `owner_kind` is `agent` for an assistant, `member` for a personal channel
visible to its owner, or `null` for an unassigned channel. The `owner_display_name` can be `null` even when the
kind is known. Clients should use the channel label when the number is missing.

Search matches a substring of the name (case- and accent-insensitive) or of the phone digits. Ordering is the stored
sort key: `A`–`Z`, then `#` last, id as tie-break; `offset` paging over it neither repeats nor skips rows while the
list is unchanged. Changes are pushed as `contacts.changed` org events with payload
`{"scope": "org" | "channel", "integration_id": "…" | null}` and nothing else (personal-line events go only to the
owner).

### Active contact

Starting a conversation with any visible colleague, org contact, channel contact or new number, on a
compatible channel. The Console modal and the app sheet use these routes; they **send no message** —
`POST …/active-contact` creates, reopens or takes over the conversation assigned to the caller, who then
types the first message in the conversation. All three routes require an identified person with write
level: a token without a person answers `403 actor_required` and a reader `403`. The domain rules (who
sees a personal conversation, the reopen matrix, where a reply lands) are in
[`inbox.md`](../concepts/inbox.md#starting-a-conversation-active-contact) and
[`contacts.md`](../concepts/contacts.md#new-conversation).

| Route | Body / parameters | Response |
|---|---|---|
| `GET /admin/v1/orgs/{org_id}/active-contact/targets` | `q` (search, at most 100 chars), `source` (`org` or a channel id), `cursor`, `limit` (default 50, clamped to 1–200) | `{sections: [{source, label, items: [{target: {kind: "contact", id}, name, phone, avatar_url, origins: [{kind, label}]}], next_cursor}]}`: org contacts and contacts of compatible channels. Colleagues do not come from this route; clients use the people list. An unknown or invisible `source` answers `404` |
| `POST /admin/v1/orgs/{org_id}/active-contact/check` | `{target, integration_id?, destination}`; `target.kind` is `phone` (`{phone}`), `contact` or `channel_contact` (`{id}`); `destination` is `{kind: "personal"}` or `{kind: "department", department_id}` | `200` `{contact: {name, phone, avatar_url}, channels: [{integration_id, label, personal_line, selected}], existing, assistant, suggested}`. Writes nothing. `existing` (when present) is `{conversation_id, scope: "company"\|"personal", version, status, department: {id, name}\|null, attended_by: {kind, name}\|null}` and is only ever a company conversation or the caller's own personal one — another person's personal conversation is never named, directly or indirectly. `suggested` is `"reopen"` or `"create"`; `assistant` is `{agent_id, name}` when the destination department has an active assistant, else `null` |
| `POST /admin/v1/orgs/{org_id}/active-contact` | `{target, integration_id?, destination, existing?, expected_version?, with_assistant?}`; `existing` is `"reopen"` (default) or `"separate"` (a personal destination only; with a department destination it is `400`) | `201` created, `200` reopened, taken over or repeated: `{conversation_id, outcome: "created"\|"reopened"\|"taken_over"\|"unchanged", personal}`. The number is always verified again on the server (a recent valid result is reused from the cache below), outside the write transaction. `with_assistant` is honoured only for a department destination whose department has an active assistant |

Availability: `GET /capabilities` reports `active_contact.available`. These routes send nothing to the
customer, and a full phone number never reaches a log or a metric.

| Code | HTTP | When |
|---|---|---|
| `invalid_phone` | `422` | Impossible format (not 8–15 digits); the provider is not consulted |
| `not_on_channel` | `409` | The provider answered that the number has no WhatsApp account |
| `channel_check_failed` | `503` | The check itself failed: provider error, timeout or unreadable answer. A technical failure never answers as if the number were invalid |
| `channel_disconnected` | `409` | The selected line is disconnected (`details.integration_id` names it) |
| `not_compatible` | `409` | The channel cannot start a conversation with this target, or the destination does not fit the line (a department on a member-owned line, an inactive department) |
| `rate_limited` | `429` | Number-check limit reached (below) |
| `conversation_changed` | `409` | `expected_version` no longer matches; `details` carries the current `existing`, and nothing is written. A request that already satisfies the desired state answers `unchanged` instead, which covers double clicks and retries |
| `assistant_unavailable` | `409` | `with_assistant` was asked but the department has no active assistant |
| `actor_required` | `403` | Token without an identified person |

Limits (uncached provider checks only, separate from the profile limits): **10 checks per minute per
person** and **20 per minute and 500 per day per line**, answering `429 rate_limited` beyond them. A valid
("exists") result is cached in memory for **10 minutes per organization and line**, so the check inside
`POST …/active-contact` normally reuses the check route's answer; failures are never cached. On a company
line, opening creates or reuses the org contact in the same transaction (also for a personal destination,
with no link back to that conversation); a member-owned line never creates one.

The older `POST …/contacts/{contact_id}/conversations` route above keeps its contract (first text,
`client_message_id`) for installed apps and applies the same verification, reopen selection, org-contact
creation and personal-visibility rules inside.

### Operation now

`GET /admin/v1/orgs/{org_id}/operation` is the snapshot of the Home block that shows the operation now. It is
one read route, with no query parameter, and it answers `200`:

```json
{
  "queue": {"count": 3, "oldest_waiting_at": 1796580000000, "department_id": "…", "department_name": "Reception"},
  "ai": {"count": 7, "by_agent": [{"agent_id": "…", "name": "Bia Attendant", "count": 5}]},
  "team": {"count": 2, "mine": 1},
  "channels": {"connected": 2, "total": 2, "online": true,
               "items": [{"channel": "whatsapp", "connected": true, "online": true}]},
  "generated_at": 1796580000000
}
```

- `queue` is the queue of `counts.queue` and of `queue=true`: `status = 'transferred'`, no `assignee_id` and a
  `target_department_id`. `oldest_waiting_at` is the smallest `COALESCE(last_message_at, created_at)` of those
  conversations, `department_id`/`department_name` is the department with the most waiting conversations
  (ties by department id). With `count = 0` the three derived fields are `null`.
- `ai` is `counts.ai`: `status = 'open'` and no `assignee_id`. `by_agent` groups those conversations by agent,
  ordered by `count` descending, up to 20 agents, each name coming from `agents.name`.
- `team.count` is every open (`status <> 'closed'`) conversation with an `assignee_id`; `team.mine` is its
  subset assigned to the caller (`status <> 'closed' AND assignee_id = actor`), so it is never greater than
  `team.count`. The Inbox `counts.mine` uses the same rule: conversations assigned to the caller with
  `status <> 'closed'`. An `assignee` filter never returns a closed conversation, so
  `assignee=<actor>&status=closed` answers an empty page.
- The queue here is `counts.queue` and the `queue=true` destination of the Inbox, the same definition as
  the `waiting` counter of `GET …/conversations/department-counts` (`status = 'transferred' AND
  assignee_id IS NULL` in the department), so the rail signal sums to this count in the same scope.
- `channels` is one item per integration kind of the organization (archived integrations are out). A channel
  is `connected` when at least one integration of that kind is `active`; `online` is the health of the
  connected ones. Today only `whatsapp` has a stored health signal (`integrations.connection_state`, written
  by the EvolutionAPI state events): it is online when the state is `connected`. Every other kind has no health
  signal, so its `online` follows `connected`. The block `online` is true only when at least one channel is
  connected and all the connected ones are online.
- Every instant is in milliseconds since 1970, like the rest of the API: `generated_at` comes from the server
  clock and `oldest_waiting_at` from `last_message_at`/`created_at`, both stored in milliseconds.

The scope is the one of the list and of `department-counts`: the organization plus the visibility of the
actor, so an operator only counts their departments and the conversations assigned to them. The channels are
of the whole organization. An org token of another organization is `403`, an unknown org is `404`.

Every conversation counter (`queue`, `ai`, `team`) uses the company line, the same rule as
`line=company` on the conversation list: only conversations whose `personal_owner_id` is null count;
personal conversations are out of every block, for managers and readers too. The
`channels` block still lists every integration kind, member-owned ones included.

Tests: `crates/poph-store/tests/conversations_operation.rs` and
`crates/poph-server/tests/conversations.rs` (`operation_snapshot_*`), plus the org isolation sweep
`crates/poph-server/tests/org_isolation.rs`.

### Attachments

`GET …/conversations/{conversation_id}/attachments/{attachment_id}` serves the bytes with the served MIME,
`Content-Length`, `Content-Disposition`, `ETag`, `x-content-sha256`, `Accept-Ranges`, `nosniff` and the restrictive
`Content-Security-Policy` headers. Only common images (`image/jpeg`, `image/png`, `image/webp`, `image/gif`),
`application/pdf` and `audio/*` are displayable and answered `inline`; every other type, including HTML, SVG,
executables, documents and text, is served as `application/octet-stream` with `Content-Disposition: attachment`.
An attachment marked `dangerous` is never displayable. It requires a bearer identity of the org and the
conversation visibility (`require_visible`; an internal conversation requires participation). Another organization,
another conversation, an invisible conversation or a non-participant answers `404 not_found`; an identity of
another org is `403`.

A single `Range: bytes=…` request is served from the local disk or the media store (S3/MinIO) in a stream, without
loading the whole file into memory: a satisfiable range answers `206` with `Content-Range: bytes start-end/total`
and the range `Content-Length`; an unsatisfiable or malformed range answers `416` with
`Content-Range: bytes */total`. A request without `Range` answers `200` with the full `Content-Length`. Access and
signature checks run before range handling, so a denied actor receives the same `403`/`404` with or without
`Range`. The test-chat attachment content route applies the same headers, range rules and displayable MIME
allowlist.

The route reads from the media store when `attachments.stored_at` is set, falling back to the local copy when the
object is missing or the store is unavailable; otherwise it reads the local copy first and falls back to the
store. The read limit is `[media] max_file_bytes`.

Each attachment item of `GET …/conversations/{conversation_id}/messages` and of the internal-chat message JSON
carries, besides `id`, `name`, `mime`, `size_bytes` and `url`, the media contract fields: `media_state`
(`pending`/`ready`/`failed`), `media_reason` (`expired`/`too_large`/`download_failed`/`storage_low` or `null`),
`kind` (`image`/`audio`/`video`/`sticker`/`document`), `voice`, `forwarded`, `dangerous`, `duration_ms`,
`extraction_status`, `extraction_reason`, `extraction_truncated`, `transcription_status`, `transcription_text`,
`transcription_language`, `transcription_model` and `transcription_cost_micros`. Each `last_message` of the
conversation list and detail also carries `media`: `{kind, duration_ms, name, transcription}` for its first
attachment or `null` when the message has none.

`exp` and `sig` are optional query parameters. When either is sent the signature must be an HMAC-SHA256 over
`{org_id}/{conversation_id}/{attachment_id}/{exp}` keyed by `POPH_MEDIA_SIGNING_KEY`, valid for 600 seconds;
a missing, invalid or expired signature in that request is `403 invalid_signature`. The Console downloads with
its bearer token and renders the bytes from a `blob:` URL, so it does not need the signing key; the attachment
`url` field of the message listing is `null` when no key is configured. No route returns a WhatsApp media URL,
`directPath`, `mediaKey` or a presigned bucket URL.

### Conversation files and media

| Method | Route | What it does |
| --- | --- | --- |
| POST | `…/conversations/{conversation_id}/files` | WhatsApp file upload (one file per message), caption and idempotency; `201`/`200`/`400`/`403`/`404`/`409`/`413`/`415`/`503` |
| POST | `…/internal-conversations/{conversation_id}/files` | internal chat file upload; participant only; `201` with the message JSON including `attachments`; no outbox |

Both routes share the multipart fields, limits and type allowlist of the Human answer section. The internal route
requires the caller to be a participant (otherwise `404`), accepts the same `file`, `client_message_id` and
`caption` fields, and writes the message and the attachment in one transaction with no outbox item and a
`message.created` event. The internal message JSON (list and create) carries `attachments` with the same item
shape as the inbox messages (including the media contract fields described in Attachments), and a file-only message has an empty
`text` while `last_message.text` previews the file name. A viewer is `403` on both uploads (the write level
required by the authorization middleware); a non-participant of an internal conversation is `404`.

### Organization events

`GET …/events` is a `text/event-stream` over `org_events`. The `id:` is the monotonic `seq`; `after` (query) and
`Last-Event-ID` (header) are cursors, and the stream resumes after the greater of the two. With `from=head`
and no cursor the stream starts at the current head and delivers only new events; any other `from` value is
`422`. Every `200` response carries `x-org-events-cursor` with the effective starting cursor of the stream (the
head when `from=head` starts without a cursor, or the greater of `after` and `Last-Event-ID`), so a client
that receives no event before a drop reconnects with `Last-Event-ID` set to that value and replays everything
written after it. The kinds are
`message.created`, `message.updated`, `conversation.updated`, `assignment.changed`, `read.updated`,
`message.reactions` and `conversation.avatar`; the data is `{seq, org_id, conversation_id, kind, payload, created_at}`.
`message.updated` carries only `{"message_id": "..."}` in the payload and is written in the same transaction
that changes a visible attachment state. The feed applies the visibility of the actor (an org token and a manager identity — `admin`/`platform` level or a `write` role with the `manager` role — see every event of a company conversation and every event without a conversation, but never an event of another person's personal conversation, which reaches only its owner; any other operator keeps the restricted feed), sends a
keep-alive every 15 seconds and answers `422` for an invalid cursor. An open stream also ends when the external
actor that opened it was offboarded: every poll tick reads that actor's cutoff once, and when the token's `iat` is
older than the stored cutoff the server closes the connection before delivering an event appended after the cut;
reconnecting answers `401`. It is scoped to the instance: the connection drops when the instance that owns it
restarts.

`GET …/events/page?after=<seq>&limit=<n>` reads the same log as a JSON page for polling clients
(`events_poll`): `after` is the exclusive cursor (default `0`), `limit` defaults to `100` and accepts
`1` to `200` (anything else is `422`). It applies the same visibility filter as the SSE feed for the
calling actor (an org token and a manager identity see every event of a company conversation or
without a conversation, never another person's personal-conversation event, which reaches only its owner;
any other actor sees only the visible conversations and internal events) and answers `{events, next_cursor, head}` with events in
ascending `seq` order, the same item shape as the SSE `data:` line, `next_cursor` as the last `seq`
of the page when more events follow and `head` as the organization log head. An identity from another
organization receives `403`.

### Members and internal chat

| Method | Route | What it does |
| --- | --- | --- |
| GET | `…/members` | departments with their actor ids, in id order with cursor |
| PUT | `…/departments/{department_id}/members` | body `{actor_ids}`; replaces the composition; manager only |
| POST | `…/internal-conversations` | body `{title?, participant_ids}`; creator plus participants, at most 100 |
| GET | `…/internal-conversations` | internal conversations of the actor |
| GET/POST | `…/internal-conversations/{conversation_id}/messages` | history and a new message; no outbox and no Case |
| POST | `…/internal-conversations/{conversation_id}/files` | one multipart file (`file`, `client_message_id`, optional `caption`); participant only; message JSON with `attachments`; no outbox |
| POST | `…/internal-conversations/{conversation_id}/read` | personal read marker |
| POST | `…/internal-conversations/{conversation_id}/participants` | body `{actor_ids}`; a participant adds participants |
| POST | `…/internal-conversations/{conversation_id}/leave` | any participant leaves |
| DELETE | `…/internal-conversations/{conversation_id}/participants/{actor_id}` | creator of the group or manager removes; a direct conversation is `409 direct_conversation` |

`GET …/members` answers one item per department with `actor_ids` and the matching
`actors: [{actor_id, display_name}]` in the same order; `display_name` is `null` while the actor has no profile.
The list of `GET …/internal-conversations` answers `ListJson<Value>` in id order with cursor, and each item
carries, besides the conversation fields, `last_message`, `unread`, `event_seq` and `display_name` on every
participant:

```json
{
  "id": "0192…", "org_id": "0192…", "channel": "internal", "title": "Reception", "type": "group",
  "created_by": "user:0192…",
  "participants": [{"actor_id": "user:0192…", "role": "creator", "added_at": 1797000000000,
                    "display_name": "Ana Souza"}],
  "created_at": 1797000000000, "updated_at": 1797000000000, "last_message_at": 1797000000000,
  "last_message": {"id": "0192…", "author_id": "user:0192…", "author_name": "Ana Souza",
                   "text": "Can you take this one?", "created_at": 1797000000000},
  "unread": 2,
  "event_seq": 42
}
```

- `last_message` is `null` when the conversation has no message. `text` is the same normalized preview of the
  external list, at most 160 characters; `author_name` is the stored name of the message author.
- `unread` counts the messages by other actors newer than the caller's read marker: a legacy marker with a null
  message id counts as read up to its `updated_at`, and no marker means everything unread. `POST …/read` resolves
  an empty body to the newest message id and zeroes it; the marker only moves forward.
- `event_seq` is the org's greatest `org_events.seq`, read in the same snapshot as the list. The Console seeds
  the badge from `unread` and ignores replayed events with `seq <= event_seq` for unread, pending and refetch
  ([`console.md`](console.md)).
- `participants[].display_name` is `null` while the actor has no profile.

An internal conversation is `channel = 'internal'`; another actor receives `404`. A new message publishes
`message.created`, a participant change publishes `conversation.updated`, and neither writes an outbox item nor
opens a Case. The caller's name from the token is remembered by the internal-chat and members handlers, with no
write when it is unchanged. Internal message JSON carries `attachments` (same item shape as inbox messages,
including the media contract fields described in Attachments), and a file-only message keeps an empty `text` with the file name as the
`last_message.text` preview. `POST …/files` accepts one file, `client_message_id` and optional `caption`, applies
the same `[media] max_file_bytes` limit and type allowlist as the WhatsApp route, and writes the message and
attachment in one transaction.

### Web Push

| Method | Route | What it does |
| --- | --- | --- |
| GET | `…/push/key` | `{enabled, public_key}`; `enabled: false` without a VAPID key pair |
| POST | `…/push/subscriptions` | body `{endpoint, keys: {p256dh, auth}}`; `201`, `503 push_disabled` without keys |
| POST | `…/push/subscriptions/lookup` | body `{endpoint}`; `{registered, id}` for the calling actor in this organization |
| POST | `…/push/subscriptions/remove` | body `{endpoint}`; removes the calling actor's subscription for the endpoint; `204`, also when absent |
| POST | `…/push/test` | body `{endpoint}`; sends one test notification to the calling actor's subscription; `{delivered, status, reason}` with `ok`, `expired`, `rejected`, `unreachable` or `not_registered`; `429` once per actor every 10 seconds and `503 push_disabled` without a VAPID key pair |
| DELETE | `…/push/subscriptions/{subscription_id}` | removes the subscription of the actor; `204`, `404` for another actor |
| GET | `…/notifications/events/{seq}` | `{notify: false}` or `{notify: true, notification: {...}}` for the event and the calling actor, with the same target rule and payload as Web Push; works without VAPID and answers `{notify: false}` for an event of another organization, an unknown sequence, a non-notifying kind or a non-target actor |

The keys come from `POPH_VAPID_PRIVATE_KEY`, `POPH_VAPID_PUBLIC_KEY` and `POPH_VAPID_SUBJECT`. The notification
carries the department and the channel, or only the channel when the conversation has no department, never the
customer name or the text. The targets are the assignee, the owner of a member-owned channel, the members of the
target department and the internal participants; another operator does not receive a push for a member-line
conversation. The endpoint is a capability URL: it travels only in request bodies, never in paths, logs or error
messages. The console runtime configuration
`GET /admin/v1/ui-config` is public and outside the organization scope.

## MCP settings and activity (`GET`/`PUT …/mcp`)

MCP is configured per organization in `org_mcp_settings`, written only through these Admin routes so that
a write-level token cannot change the policy.

- `GET /admin/v1/orgs/{org_id}/mcp` (Read) returns `{enabled, toolsets, external_actions, endpoint_url,
  protocol_versions, server_version, limits, version, instance_enabled}`. Each toolset entry is
  `{id, enabled, writes, tools, read_tools, write_tools, flags}` computed from the live catalogue:
  `writes` is the effective write-tool permission stored for the organization, `tools` counts
  the tools of the toolset, `read_tools` the read-only ones, `write_tools` the write, destructive and
  external ones, and `flags` lists `external`, `ai_cost` and `destructive` when they apply. Without a
  stored row the response has `enabled=false`, the default toolsets (all except `agent_testing`),
  `external_actions="confirm_when_supported"` and `version=0`. `endpoint_url` is `[mcp] public_base_url`
  plus `/mcp`, or the trusted request authority plus `/mcp`; `instance_enabled` mirrors `[mcp] enabled`
  and `limits.max_upload_bytes` is the effective upload cap (the smaller of `[mcp] max_upload_bytes` and
  `[media] max_file_bytes`).
- `PUT /admin/v1/orgs/{org_id}/mcp` (Admin) takes `{enabled, toolsets, external_actions, version}`.
  `toolsets` accepts `{id, enabled, writes}` entries or bare toolset ids (enabled, with the default
  writes); every id must be a known toolset and `external_actions` one of `confirm_when_supported`,
  `always_confirm` or `off` (other values are `400 validation_error`). `writes` omitted uses the
  toolset default: `false` for `inbox`, `agents`, `knowledge`, `catalog`, `team`, `channels`, `flows`
  and `cases`, `true` for the other toolset ids. `writes: true` with `enabled: false` answers
  `400 invalid_request` naming the toolset, and a disabled toolset is stored with `writes: false`.
  The stored `toolsets_json` is an array of `{id, enabled, writes}` objects for every known toolset;
  rows written before this shape with bare ids or `{id, enabled}` entries stay readable (a bare id
  enables writes; an object without `writes` uses the toolset default). The write is conditional on
  `version` (the value read before, `0` when never saved): a mismatch answers `409 version_conflict`
  with `{expected_version, current_version}` in `details`. It writes the `update mcp_settings` audit
  row, invalidates the MCP settings cache so the next MCP request sees the change, and returns the
  saved settings in the `GET` shape with the new `version`.
- `GET /admin/v1/orgs/{org_id}/mcp/activity?cursor&limit` (Admin) lists `ListJson` of the audit rows of
  the organization with `via='mcp'`, newest first: `id`, `action`, `entity`, `entity_id`, `tool` (the
  tool name for `mcp.tool_call` rows), `actor_id`, `actor_kind`, `key_label` (the token label when the
  actor is an administrative token; `global:<label>` for a global token), `outcome`, `http_status`,
  `duration_ms` and `created_at`. It never returns a token value or hash, and never lists rows of another
  organization.

## Test chat of the Console

The Console opens a test conversation of the agent, sends the customer message with attachments and receives the
turn through the connection, without waiting for the whole answer. It is the contract of the chat tab (HR-46) and of
the why panel (HR-47).

### Routes

| Operation | Route | Effect |
| --- | --- | --- |
| create conversation | `POST /admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat` | opens a new conversation with memory reset (`channel = "test"`, without integration) and returns `201` with `id`, `status`, `version` |
| list | `GET …/test-chat?limit=&cursor=` | test conversations of the agent, most recent first, with `message_count`, `answered_turns` (turns with state `done` and no error) and `last_turn_state` (`done`, `failed`, `running`, `skipped` or null) |
| history | `GET …/test-chat/{conversation_id}` | `{conversation, messages, turns}`; each message brings `attachments` (`id`, `name`, `mime`, `size_bytes`, `sha256`, `has_text`, `media_state`, `media_reason`, `kind`, `voice`, `forwarded`, `dangerous`, `duration_ms`, `extraction_status`, `extraction_reason`, `extraction_truncated`, `transcription_status`, `transcription_text`, `transcription_language`, `transcription_model`, `transcription_cost_micros`), and each turn brings `jev`, `retrieved`, `tools`, `tool_calls`, `timings`, tokens, `error` and `files_out[]` |
| send message | `POST …/test-chat/{conversation_id}/messages` | `multipart/form-data` body with `text` (optional) and `file` (zero or more) → `text/event-stream` response |
| reopen | `POST …/test-chat/{conversation_id}/reopen` | requires `If-Match`; returns the conversation to `open` (the same effect as `conversations/{id}/reopen`) |

### Files the agent sent (`files_out`)

Each turn of the history brings `files_out[]` with the files the **agent** enqueued to send in that turn
(`send_file`, HR-24). It is what lets the Console download or preview the file through the library content
route — before, the history only brought the customer's attachments.

| Field | Content |
| --- | --- |
| `id` | id of the item in the output queue |
| `turn_id` | turn that generated it |
| `seq` | sequence of the item inside the turn, derived from the file (it is the idempotency key of the send, not the order `1, 2, 3`) |
| `file_id` | id in the agent library — it is what the route `/files/{file_id}/content` accepts |
| `name`, `mime`, `size_bytes`, `sha256` | presentation metadata, the same ones the customer received |
| `state` | real state of the item in the queue (`pending`, `sending`, `sent`, `failed`) |
| `created_at` | creation of the item (ms) |

Rules:

- **Files only.** Text and presence items do not enter the list; a turn that sent no file brings `files_out: []`
  (never `null`).
- **No blob path.** The response brings no blob reference, no stored content JSON, nor the blob path; the content only comes out
  through the content route, with authorisation.
- **A file deleted from the library after the send** stays listed (the history is a record of what left), and the
  download answers `404 not_found` — expected behaviour, not a contract error.
- No new route: `files_out` comes out inside the history that already exists.

### Tool calls per turn (`tool_calls`)

Each turn of the history brings `tool_calls[]`, the detail of each tool call the model made. `tools` remains the
list of names, in the same format as before; `tool_calls` is what lets the why panel separate an executed call from
a refused one and show what went back to the model.

| Field | Content |
| --- | --- |
| `name` | name the model asked for |
| `round` | round of the tool loop (0 = first answer of the model) |
| `order` | order of the call inside the turn, starting at 1 |
| `state` | `executed` or `refused` |
| `reason` | when `refused`: `not_enabled`, `unknown`, `argument_invalid`, `execution_error`, `call_limit`, `outside_turn` or `already_done`; `null` when executed |
| `duration_ms` | duration of the execution (zero in the refusals before running) |
| `arguments` | summary of the arguments: compact JSON in text, cut at 1024 characters with `…[truncated]`; a field value whose name looks like a secret (`token`, `senha`, `secret`, `key`, `api_key`, `password`, `authorization`, `credencial`) comes out as `[redigido]` |
| `result` | summary of the text returned to the model, cut at 1024 characters with `…[truncated]` |

Rules:

- A turn without a call brings `tool_calls: []`; an old turn (written before HR-47b) brings `tools` with the list
  of names and `tool_calls: []` — no read breaks.
- `tools` keeps the previous behaviour: it lists every call that reached the loop, including the refused one. What
  separates them is `tool_calls`.
- No integration secret, provider key or token comes out here: the arguments belong to the model and go through the
  redaction by field name; the result is the output of the tools themselves.
- The same field comes out in the turn listing of the conversation (`GET …/conversations/{id}/turns`).

### Events of the `text/event-stream`

Each event has a sequential `id` (starting at `1`), `event:` with the name and `data:` with one-line JSON. The
order is that of the turn:

| Event | Data | When |
| --- | --- | --- |
| `message` | `conversation_id`, `message_id`, `text`, `attachments[]` | first, before the turn opens: it confirms what was written |
| `start` | `turn_id`, `agent_id`, `conversation_id` | the turn opened in the database |
| `text` | `delta` | each piece of the model answer, in order |
| `base` | `sources[]` | excerpts of the base that entered the prompt |
| `ferramenta` | `name`, `round` | the model asked for a tool |
| `transferencia` | `department_id`, `risk_type`, `guidance` | the G1 transferred the conversation |
| `end` | `turn_id`, `state`, `reason`, `text`, `error`, `model_call_failed`, `messages[]`, `input_tokens`, `output_tokens`, `model`, `timings` | the turn ended (with or without an answer) |
| `error` | `code`, `message` | the turn could not even start (storage failure) |

`end` is always the last event of a turn that managed to start. `state` uses the vocabulary of the database: `done`,
`failed` or `skipped`.

### Rules

- **One turn per conversation.** With another turn in flight, the route answers `409 turn_in_progress` before
  writing the message; the second tab does not enter the turn that is already running.
- **Disconnection cancels.** Closing the connection triggers the cancellation of the turn: it ends `failed`, the
  slot is released and **nothing** is written in the `outbox` — there is no partial answer sent.
- **Without the model key** the route answers `503 turn_unavailable` (the turn is not on in this server), instead
  of opening a turn that would never answer.
- **Attachments** go through the `poph-files` store and read steps: any non-empty file up to the intake limit is
  stored (dangerous types are kept for download and never read), the real type comes from the content, and the
  document extraction runs in an isolated process. The extracted text enters the prompt as untrusted content; an
  **image** (JPEG/PNG/GIF/WebP) goes to the model as a multimodal part (up to 4 per turn, 5 MB per image, 8 MB in
  total — `docs/concepts/turn.md` §13). A refused file (empty, above the limit or unreadable) answers `400
  validation_error` with `details.field = "file"`.
- **Isolation:** a token from another org receives `403` on every route; a conversation of another agent receives
  `404`.
- The server does not hold the stream behind a proxy: the response carries `x-accel-buffering: no` and
  `cache-control: no-cache`, and a `ping` every 10 s keeps the connection alive before the first turn event.

## State of the proof (what each test guarantees)

Parity is "the same operation through both paths reaches the same state in the database/JSON", not "both answered
200". Every test below is in `crates/poph-server/tests/api.rs`.

| Resource | CLI×API parity proof | What is compared |
| --- | --- | --- |
| Organisations | `org_and_token_cli_api_parity` | create, change and delete: JSON fields and absence in the database after the deletion |
| Tokens | `org_and_token_cli_api_parity` | create, revoke (delete) and read: label and situation |
| Categories | `category_and_department_cli_api_parity` | create, change and delete: name, description and absence after the deletion |
| Departments | `category_and_department_cli_api_parity` | create, change and delete: name, description and absence after the deletion |
| Agents | `agent_cli_api_parity` | create, change and delete: agent fields and absence in the database after the deletion |
| Instructions | `instructions_api_parity_isolation_and_audit` | write, change and delete: fields, structured JSON and composed markdown, through both input formats |
| Knowledge base (groups and items) | `knowledge_cli_api_create_update_delete_parity` | create, change and delete group and item: fields written and absence after the deletion |
| Base × agent (link and reindexing) | `agent_knowledge_group_link_cli_api_parity`, `reindex_cli_api_parity` | link read from the database through both paths; cross reindexing (CLI then API, and the reverse) returning the same index report |
| Products | `product_cli_api_persistence_parity` | create, change and delete: price in cents, category, situation and link |
| File library | `library_cli_api_upload_parity`, `library_cli_api_lookup_and_delete_parity` | upload: name, description, mime, size, `sha256` and blob path equal; lookup and deletion: same fields and absence in the database |
| Integrations | does not apply (exception) | the CLI has no such resource; the API is the reference (`integration_lifecycle_isolation_and_secrets`) |
| Conversations, messages, turns and `reopen` | does not apply (exception) | the CLI has no conversation command; proven by `conversations_messages_and_turns_expose_org_scoped_data` |
| Test chat (SSE, attachments, cancellation, two tabs) | does not apply (exception) | the CLI has no test chat command; proven by `crates/poph-server/tests/test_chat.rs` |
| File content (library and attachment) | does not apply (exception) | the CLI reads the local blob and has no test chat command; proven by `crates/poph-server/tests/file_content.rs` |

Other proofs required by HR-21, each one in a single test:

- **Version conflict (412) per editable resource:** `all_updates_reject_stale_version` walks every published edit
  (org, category, department, agent, instructions, integration, group and item of the base, product and `reopen`)
  and demands `412 version_conflict` in each one.
- **Org isolation of every published route:** `org_isolation_covers_all_published_operations` compares the set of
  OpenAPI operations with an explicit list and calls each one with a token of org A against org B, demanding
  403/404. A new published route without an entry in the list makes the test fail. The two global org operations
  (`GET` and `POST /admin/v1/orgs`, which only the global token reaches) stay out of it and are proven by
  `org_token_lists_only_its_org` and `org_token_cannot_create_org_or_token`.
- **Audit of every published write:** `all_openapi_writes_require_audit_coverage` compares the writes of the OpenAPI
  with an explicit list; a new write route without coverage makes the test fail.

## Scope of the inventory

**Delivers:** administration over HTTP (and through the generated TypeScript client) of orgs, tokens, categories,
departments, agents, instructions, knowledge base (groups, items, link to the agent and reindexing), products,
integrations (lifecycle), file library (upload, listing, lookup and deletion) and consultation of the history
(conversations, messages, turns and reopening of a transferred conversation). Every write is audited with an
identified actor; every edit has version control; every collection is paginated by cursor; every error comes out in
the `{code, message, details}` format — including 404 and 405.

## Plugin manifest and integration configuration

A plugin integration can only be configured if the server knows the **manifest** of that `kind` — it is the manifest
that says which fields exist, which are required and which are secret. The manifest is born in the plugin handshake
(`docs/reference/plugin-protocol.md`) and the installation declares where it lives:

```toml
[[plugins.integrations]]
kind = "eco"
program = "/opt/poph/plugins/poph-plugin-eco"
# arguments = []
```

**Manifest route:** `GET /admin/v1/orgs/{org_id}/manifests/{kind}` returns the whole manifest (`name`, `kind`,
`version`, `protocol`, `capabilities`, `limits`, `configuration`, `secrets`), with the last two in JSON Schema
format. Errors:

| Situation | Response |
| --- | --- |
| `kind` without a declared plugin | `404 not_found` (`details.kind`) |
| declared plugin that does not answer the handshake | `503 manifest_unavailable` |
| token of another org | `403 forbidden` |

The manifest is resolved **once per process**: the server brings the plugin up through the supervisor, reads the
manifest, shuts the process down and keeps the result in memory (a failure stays in the cache for 30 s). If the
plugin changed, restart the server. The route is a read, does not audit and returns no customer data — the org scope
only exists to inherit the token scope of the other routes.

**List of the declared plugins (HR-48b).** `GET /admin/v1/orgs/{org_id}/manifests` answers which types exist, so
that the screen does not need to guess the `kind`:

```json
{ "items": [
  { "kind": "eco", "situation": "ok", "name": "Eco", "version": "0.1.0" },
  { "kind": "whatsapp", "situation": "unavailable",
    "message": "the plugin of this type did not answer the handshake; check the program declared in `[plugins].integrations`" }
] }
```

- One item per declared `kind`, in the order of the `kind` (deterministic). It does not paginate: it is configuration
  **of the instance**, it does not grow with use — that is why the list has no `next_cursor` nor `?limit`.
- `situation` is `ok` (manifest read: `name` and `version` filled) or `unavailable` (declared plugin that did not
  answer: `name`/`version` absent and `message` with the operation phrase). **A broken plugin does not bring the list
  down** — the item comes out marked and the others answer.
- The resolution is the same as the consultation by type and uses the same cache: the first listing brings each
  plugin up once; the following ones read from memory (including the failure, for 30 s).
- The item brings only metadata of the plugin. **Never** the program path, arguments, `config_json`, secret or blob
  path.
- `401` without a token; `403` with a token of another org (the list is of the instance, but the path is of the org,
  like the other routes — the org is not inferred from the token).

**Configuration and secret in the `POST`/`PATCH` of an integration.** With the manifest available:

```json
{
  "kind": "eco",
  "config_json": { "sender": "Loja", "mode": "inverter" },
  "secrets": { "token": "..." }
}
```

- `config_json` is validated against the `configuration` of the manifest; `secrets` against the `secrets`. Missing
  required field, wrong type, value outside the `enum`, number outside the range, text outside
  `minLength`/`maxLength` or a field that is not in the schema → `400 validation_error`, with `details.field` in the
  path (`config_json.sender`, `secrets.token`, and nested when there is one).
- Without a manifest (type not declared, like `whatsapp`), `config_json`/`secrets` remain refused with
  `422 manifest_unavailable`, except in the `whatsapp` integration the fields `evolution_instance_name` (1–120
  characters) and `department_id` (only on a channel without an assistant, validated as described below), which are
  the only ones written; an integration **without** configuration is created as before.
- With a manifest, the creation is already validated: what the schema requires is charged at once, even if the body
  brings no configuration.
- `config_json` in the `PATCH` **replaces** the whole configuration on the per-agent route and on an org `PATCH`
  without an owner or assistant target, with one `whatsapp` rule: an omitted `evolution_instance_name` keeps the
  current explicit name, so a department-only edit carries it forward and cannot release the paired account; an
  explicit `null` removes it. A secret-only `PATCH` whose `config_json` is omitted-equivalent (`null` or `{}`)
  leaves the stored configuration unchanged, including the explicit name and department. On the org route with an
  owner or assistant target (`agent_id` or `owner_actor_id`) present, the configuration is merged into the current
  stored configuration inside the write transaction instead: server keys such as `phone` and the instance name are
  preserved even when the Evolution mirror updates the phone concurrently, and
  `config_json.evolution_instance_name` is refused (`422 validation_error` on `evolution_instance_name`) because a
  target change keeps the same instance.
  On both routes a client `config_json.phone` is refused with `422 validation_error` (`details.field:
  "config_json.phone"`) because the connected number is written only by the Evolution mirror and is carried over
  from the stored row on every update, including while a phone mirror runs concurrently. On `whatsapp`, any
  `update` accepts only `evolution_instance_name` and `department_id` in `config_json`; any other key answers
  `422 validation_error` on `config_json.<key>`. Changing the effective instance name while the channel is not
  `disconnected` (any state other than `disconnected`, such as `connected` or `awaiting_scan`) answers `409
  conflict` (`details.field: "evolution_instance_name"`) without calling Evolution and leaves the configuration
  intact: this covers renaming or removing a live explicit `evolution_instance_name` and also setting a new
  explicit name on a derived-name or declared-name line (where the effective name comes from
  `[[evolution.instances]]` or `poph-<integration>`); after disconnecting, the change is accepted and
  provisioned. The same effective-name guard runs again under the pairing/rename lock before provisioning. The write schema omits `connection_state` on both `POST` and `PATCH`, and sending it (including an
  explicit JSON `null`) is refused with `400 validation_error` (`details.field: "connection_state"`): only the
  Evolution-verified WhatsApp
  `qrcode` (pairing), `state` and `disconnect` routes and signed webhook connection events write it, so an
  ordinary edit cannot manufacture a disconnect. Release, rename, pairing and deletion are joined under the
  same synchronization and the configuration write requires the current state to be `disconnected` in the
  writer, so a concurrent QR, state read or delete cleanup cannot open a name after it is released. Pairing
  creates or reuses the provider instance first and then records `awaiting_scan` before applying settings,
  registering the webhook or calling connect; a failed or empty connect reply therefore leaves the name
  non-releasable until a verified state read, logout or signed state event reconciles it.
  `evolution_instance_name`
  is parsed, ownership-checked and provisioned only for `kind = whatsapp` on both `POST` and `PATCH`; on a
  manifest plugin it is ordinary plugin configuration and never reaches Evolution nor reserves an instance
  name. In `secrets`, only the names sent change (`""` removes). It is not possible to remove a required secret.
- **The secret never comes back:** the response brings `has_secret` and `secrets_filled` (names). The value is
  written encrypted in `integrations.secrets_enc` (AES-256-GCM, key derived by HKDF-SHA256 from `POPH_CIPHER_KEY`)
  and only leaves the process in the plugin handshake.
- **Without the cipher key** the server writes no secret: `503 cipher_unavailable`. If the variable changes, the old
  secrets become unreadable (`has_secret: true`, `secrets_filled: null`) — write them again.
- `config_json` comes back on the read as `configuration`; every write requires `If-Match` (428/412) and raises the
  version.

## Exporting and importing the organisation

Two routes for the Console to close the operation part. The **file format is the same** as the CLI
(`poph backup export`/`import`, HR-53): whoever generates on one side opens it on the other.

### Export — `GET /admin/v1/orgs/{org_id}/backup`

- **Without `with_conversations`** (default) it carries the configuration of the org, the catalogue (categories,
  departments, products), the agents with instructions and links, the knowledge base, the file library and the
  integrations. **With `with_conversations=true`** it also carries conversations, messages, attachments, turns, the two
  queues and the carts.
- Response: the JSON file (`Content-Type: application/json`,
  `Content-Disposition: attachment; filename="<slug>-backup-<AAAAMMDD-HHMM>.json"`,
  `X-Content-Type-Options: nosniff`, `Cache-Control: private, no-store`). The timestamp is UTC.
- **The secret never leaves:** the integration carries `has_secret` and the **names** of the filled fields
  (`secrets_fields`); the value and the encrypted blob (`secrets_enc`) stay in the database. Without the cipher key,
  `secrets_fields` comes out `null` and only the mark says that there was a secret.
- **The blob path never leaves:** the file keeps `sha256` and the content in base64; the path is recalculated on the
  import.
- `with_conversations` with a value that is not `true`/`false` → `400 validation_error`.
- A library file without content on the disk → `409 backup_incomplete` (nothing is delivered halfway); the file name
  goes in `details.name` and the path does not appear.
- **Access:** without a token → `401`; token of another org → `403`. It applies to both routes and is checked before
  reading the body.

### Import — `POST /admin/v1/orgs/{org_id}/backup/import`

- **Raw body** `application/json` with the file from `…/backup` (or from `poph backup export`), up to **64 MB**;
  above that → `413 payload_too_large`, refused without loading the whole body. It is not multipart.
- **The org of the path is the destination** and has to exist (`404` if it does not). The ids of the file are
  preserved; importing neither duplicates nor **deletes** what is not in the file.
- **Overwrite is refused by default (HR-48e-3):** if any row of the file already exists in the org (located by the
  key of the table), the import **writes nothing** and answers `409 import_overwrites`, with `details.tables`
  (table → rows), `details.lines` (total) and `details.examples` (up to 5, in the format `table: slug` or
  `table: id`). It is the case of reimporting an old file, which would revert what changed after it.
  `?overwrite=true` authorises the update; the report then shows `updated` per table. A clean destination (org
  without those rows) enters without the parameter; `overwrite` with a value that is not `true`/`false` → `400
  validation_error`.
- **Conflict refuses before writing:** if the destination already has an agent/product/category/department/group with
  the same key and another id — or if an id of the file already exists in the instance in **another** org — the
  response is `409 conflict`, with up to 5 items in `details.conflicts` and the rest in `details.conflicts_more`, and
  **nothing** is written. A natural key conflict takes precedence over `import_overwrites` and is refused **even
  with `?overwrite=true`** (there is no "merge").
- **Invalid file** (truncated JSON, another format, unknown `format_version`) → `400 invalid_backup`, without writing
  anything.
- **Secrets:** the integration enters without the secret value; the report brings `secrets_to_reenter` and the value
  has to be typed again in the Integrations tab.
- **Automatic reindexing:** with the embedding model installed, the base and the catalogue of the org become
  searchable at once (`index` in the report). Without the model, the material enters, `index` comes out at zero and
  `notice` says what to run (`poph kb reindex`, `poph product reindex`) — never an empty index in silence.
- **Report (`200`):**

```json
{
  "org": { "id": "0192…", "created": false },
  "with_conversations": false,
  "tables": { "agents": { "inserted": 1, "updated": 0 }, "…": {} },
  "total": 9,
  "secrets_to_reenter": 1,
  "index": { "knowledge_base": { "agents": 1, "passages": 2 }, "products": { "passages": 1 } },
  "notice": null
}
```

- The import is audited (`backup_import`); the export is a read and generates no record.

## Example company — `POST /admin/v1/orgs/example`

Creates a fictional English bicycle store (`Aurora Bikes Store`, slug `aurora-bikes`) with one department
(`Human Support`), one active assistant (`Ava`, human handoff enabled to that department), two product
categories, six products with their own dollar price text (for example `US$ 89.00` for the `Trail Helmet`),
one knowledge group and six articles. The store comes from the embedded backup asset
`crates/poph-server/assets/example-org.json` (`poph-backup-org` format, version 2) and is written by the same
import mechanism as `POST …/backup/import` (the store import of the snapshot into a new org), without any
side route into the tables.

- **Access:** global token only. Without a token `401 unauthorized`; an organization token receives
  `403 forbidden` (the same rule as `POST /admin/v1/orgs`).
- **What the call does:** imports the asset into a new organization. The organization row gets a fresh
  UUID v7 id, current creation and update timestamps and `external_tenant_id = "pop-harness-example-store"`;
  the assistant, articles, products, department and categories keep the fixed ids of the asset. Conflicts
  with an org that already uses the slug, an id or a natural key answer `409 conflict` before writing
  anything (`details.conflicts` carries up to five items).
- **Idempotent:** the example organization is recognized by
  `external_tenant_id = "pop-harness-example-store"`. A repeated call finds it and answers `200` with
  `created: false` and the same org id; it creates no second org, assistant, article or product and keeps
  whatever the organization changed since creation (name, for example). The creation answers `201` with
  `created: true`.
- **Index ready on return:** before answering, the org's knowledge base and product catalog are synchronized
  through the same reindex as the backup import (the call waits for it). With the embedding model installed,
  the answer carries the passage counts. Without the embedding model the organization is still created and
  `notice` says the index stayed pending (run `poph kb reindex` and `poph product reindex` after installing
  the model, or repeat the call); `index` comes out with zero passages.
- **Suggested questions:** the response carries `suggested_questions`, three strings in order: one answered
  by an article (`How long is the frame warranty on a bicycle from Aurora Bikes Store?`), one by a product
  (`How much does the Trail Helmet cost?`) and one that asks for a human handoff
  (`I want to speak to a human agent right now. Please transfer me.`).
- **Deletion and creation again:** the normal organization deletion applies (`DELETE
  /admin/v1/orgs/{org_id}`; with the assistant present it requires `?force=true`, otherwise `409`). After the
  deletion, calling this route again creates a new organization with a new id and the complete example
  content; nothing from the previous organization remains.
- **Audit:** the creation registers `create_example` on entity `org` with the org id, by the administrative
  actor; the repeated call writes no audit record. No token or secret enters the response or the audit.
- **Response (`201` created, `200` already existed):**

```json
{
  "org": {
    "id": "019b…",
    "name": "Aurora Bikes Store",
    "slug": "aurora-bikes",
    "status": "active",
    "config": {},
    "external_tenant_id": "pop-harness-example-store",
    "version": 1,
    "created_at": 1798200000000,
    "updated_at": 1798200000000,
    "agents_active_count": 1
  },
  "created": true,
  "suggested_questions": [
    "How long is the frame warranty on a bicycle from Aurora Bikes Store?",
    "How much does the Trail Helmet cost?",
    "I want to speak to a human agent right now. Please transfer me."
  ],
  "index": {
    "knowledge_base": { "agents": 1, "passages": 6 },
    "products": { "passages": 6 }
  },
  "notice": null
}
```

- **Why panel:** the reason of an answer (retrieved passages, tool calls, timings) is read from the agent's
  Test chat turn (`GET …/agents/{agent_id}/test-chat/{conversation_id}`) and appears in **Why →** there; the
  Console inbox conversations do not show that panel.

## Org-level integrations and channels without an assistant

The org-level routes `GET/POST /admin/v1/orgs/{org_id}/integrations`,
`GET/PATCH/DELETE /admin/v1/orgs/{org_id}/integrations/{integration_id}` and
`POST/GET/POST …/orgs/{org_id}/integrations/{integration_id}/whatsapp/{qrcode,state,disconnect}` reuse the per-agent
handlers, the Evolution provisioning, the instance name and its lock. They check `require_org` first, need `Read`
on `GET` and `Write` on writes, and the per-agent routes stay the same (they answer `404 not_found` for the reserved
anchor id).

The creation body accepts `agent_id`: omitted or `null` creates a channel without an assistant (the store resolves
the reserved `no-assistant` anchor in the same transaction); an agent id attaches an ordinary unreserved agent of
the same organization. A reserved, foreign or unknown agent answers `404 not_found`; a malformed id answers
`422 validation_error` on `agent_id`. Every integration JSON response (org and per-agent routes) carries
`agent_id`, which is `null` when the channel has no assistant and the assistant id otherwise; the anchor id never
leaves the API. A WhatsApp `kind` spelling with spaces or another case is trimmed and stored as `whatsapp`.

**Owner of a channel.** Every integration JSON response (org and per-agent routes) also carries `owner_kind`
(`agent` when an assistant answers it, `member` when an internal user owns it and `none` when it has no assistant
and no owner) and `owner_actor_id` (`user:<id>` when a member owns it, `null` otherwise); `agent_id` stays `null`
on a member-owned channel. `POST /admin/v1/orgs/{org_id}/integrations` accepts `owner_actor_id`: omitted or `null`
creates a channel without a member owner under the rules above; a string creates a channel owned by that internal
user and requires the manager authority (`manager`, `admin`, `owner`, platform or org token; `operator` and
`viewer` answer `403 forbidden`), without changing the authority of an ownerless creation. The value is trimmed
and must have 1 to 200 characters (`422 validation_error` on `owner_actor_id`); a non-string value answers
`422 validation_error` on `owner_actor_id`; an offboarded actor answers `409 conflict`. The Harness has no member
directory, so any non-offboarded actor id within that format is accepted. A member-owned channel points to the
reserved `no-assistant` anchor, resolved in the same write transaction as the `owner_actor_id`; nothing is written
on a refusal. On `POST`, `owner_actor_id` is mutually exclusive only with a non-null `agent_id` (`422
validation_error` on `owner_actor_id` when both are non-null); a `null` value beside a non-null value of the other
key is ignored (the non-null target wins) and both `null` target no assistant and no owner. `owner_actor_id` is
also refused together with a `department_id` key in `config_json`, even `null` (`422 validation_error` on
`department_id`). A member-owned channel needs no department: `department_required` does not apply to it. The
per-agent create and `PATCH` routes refuse `owner_actor_id` with `422 validation_error` on `owner_actor_id`; the
org `PATCH` accepts it under the owner-change rules below. On a channel owned by a member, changing the owner or
the assistant (`PATCH` with `agent_id` or `owner_actor_id`, including `null`), disconnecting it
(`POST …/whatsapp/disconnect`) and deleting it (`DELETE`) require the manager authority; changing an ordinary
channel to a member-owned one (`PATCH` with a non-null `owner_actor_id`) also requires the manager authority
(`403 forbidden` for `operator` and `viewer`; checked before any version check, write, audit row, conversation
re-pointing or Evolution call; on the org disconnect route the authorization check runs before the mutation lock
and the Evolution target resolution, so an unconfigured or ambiguous instance does not mask the `403` for an
operator). Ordinary assistant-owned and assistant-less channels without an owner keep today's access rules for
those three operations.

The org list accepts `owner_actor_id` as a query filter (`GET /admin/v1/orgs/{org_id}/integrations?owner_actor_id=`):
it returns only the integrations of the organization whose `owner_actor_id` equals the trimmed value, combined
with `limit`/`cursor` pagination. An unknown value returns an empty page; an empty value answers
`400 validation_error` on `owner_actor_id`. Another organization's integrations are never listed, filtered or not.
The API does not refuse a phone number already connected in another channel, whether that channel belongs to an
assistant, to no assistant or to another member: there is no backend duplicate-number guard, and the Console
detects the duplicate number and warns instead.

WhatsApp configuration accepts `department_id` only on a channel without an assistant and without a member owner;
with an assistant or a member owner it answers `422 validation_error` (a member-owned channel rejects the key even
as `null`). The department must be an `active` department of the same organization, otherwise
`422 validation_error`. A channel without an assistant and without a member owner that omits `department_id`,
while the organization has at least one active department, answers `422 department_required`
(`details.field: "department_id"`); with no active department it is accepted without a department.
`department_id: null` is treated as absent.

**Changing the owner or the assistant (`PATCH` of the org route).** The org `PATCH` accepts `agent_id` and
`owner_actor_id`; omitting both keeps the current owner and assistant. A request names at most one target:

| Body keys | Target | Notes |
| --- | --- | --- |
| `{agent_id: "<id>"}` | ordinary assistant `A` | attaches an `active`, non-reserved assistant of the same organization; `owner_actor_id` is cleared |
| `{agent_id: null}` | no assistant (`none`) | reserved `no-assistant` anchor, no owner; department rules below |
| `{owner_actor_id: "<actor>"}` | member owner `M` | `user:<id>` trimmed, 1 to 200 characters, actor not offboarded; anchor + `owner_actor_id`; manager authority; no department |
| `{owner_actor_id: null}` | no assistant (`none`) | releases the owner; the number stays connected; department rules below |
| both keys `null` | no assistant (`none`) | same as the two previous rows; department rules below |
| both keys present in any other combination | — | `422 validation_error` on `owner_actor_id` (`provide either agent_id or owner_actor_id, not both`) |

On `PATCH` the combination rule is strict so no value silently wins: both keys appear together only when both
are `null`; a mixed `null`+value body or two values answer `422 validation_error` on `owner_actor_id` (unlike
`POST`, which ignores a `null` beside a non-null target).
On the org `PATCH`, `owner_actor_id` follows the same validation as creation: a non-string value answers `422`
on `owner_actor_id`, an empty or over-long value answers `422 validation_error` on `owner_actor_id`, and an
offboarded actor answers `409 conflict`. Changing a channel to a member owner, changing any field of a member-owned
channel's owner or assistant, and releasing or replacing a member owner require the manager authority (`403
forbidden` for `operator` and `viewer`, checked before the version guard, any write, audit row, conversation
re-pointing or Evolution call). A `department_id` key in `config_json` (even `null`) or a department operand with
a member target answers `422 validation_error` on `department_id`; `department_required` does not apply to a
member-owned channel. For target `none`, `config_json.department_id` follows the rules above (when the
organization has active departments, a missing department answers `422 department_required`; an inactive, foreign
or unknown department answers `422 validation_error` on `department_id`), including when a member owner is being
released. For target `A`, a department answers `422 validation_error` on `department_id`; changing to an assistant
removes `department_id` from the configuration, changing to `none` records it there, and changing to a member
removes it. An invalid, inactive, reserved or foreign assistant, or a malformed `agent_id`, answers `422
validation_error` on `agent_id`. The client `config_json` is accepted only as an authorized overlay
(`evolution_instance_name`, `department_id` for `whatsapp`; the plugin keys for another kind): it is rejected if
it carries `phone` (`422 validation_error` on `config_json.phone`) or an unauthorized `whatsapp` key
(`config_json.<key>`), and it is merged into the current configuration read inside the write transaction,
preserving `phone` and every other existing key. A `PATCH` that changes the owner or the assistant cannot carry
`evolution_instance_name` in `config_json`: any value, including `null`, answers `422 validation_error` on
`evolution_instance_name` before any Evolution provisioning, so the instance stays the same across owner changes.
All target validation (assistant, member owner, department, version, configuration, manifest and instance name)
runs before any Evolution provisioning; an invalid target or stale version answers `422`/`404`/`409`/`412`
without calling Evolution, and the store revalidates the target and version inside the write transaction before
persisting. `If-Match` is required (`428` without it) and a different
version answers `412 version_conflict` without writing anything; an integration of another organization answers
`404 not_found`. The per-agent `PATCH` keeps refusing `agent_id` (`changing the assistant is not supported`) and
`owner_actor_id` (`the per-agent route does not change the owner`) with `422 validation_error`. An owner change on
a connected number keeps the same instance and makes no Evolution call (no new QR): the number keeps its phone,
`evolution_instance_name` and connection state.

The integration row and the conversation/Case re-pointing commit in one transaction with the target validation;
a configuration column that is corrupt JSON or not an object is refused without writing. The store invariant is
enforced on every write: `owner_actor_id` is set only with the `no-assistant` anchor, an ordinary assistant clears
it, and a member-owned channel carries no `department_id`. Non-closed conversations of the integration change to
the new assistant and are re-pointed as follows, each changed conversation with `version + 1` and one
`conversation.updated` event, and its open Cases move to the new assistant too:

| Transition | Conversations (non-closed) | Cases | Closed conversations |
| --- | --- | --- | --- |
| A→B | `agent_id = B`; state, assignee and target department unchanged | open Case `agent_id = B` | untouched |
| A→none | `agent_id` = anchor; `open` becomes `transferred`, `assignee_id = NULL`, `assigned_at = NULL`, `target_department_id` = the channel department; `transferred` keeps state, assignee and target department | open Case `agent_id` = anchor | untouched |
| none→A | `agent_id = A`; state, assignee and target department unchanged | open Case `agent_id = A` | untouched |
| A→member / none→member | `agent_id` = anchor; `open` and unassigned `transferred` become `transferred`, `assignee_id` = the new owner, `assigned_at` = now, `target_department_id = NULL`; `transferred` already assigned to a human keeps state, assignee and target department | open Case `agent_id` = anchor | untouched |
| member→other member | `agent_id` = anchor; `open` and unassigned `transferred` become `transferred`, `assignee_id` = the new owner, `assigned_at` = now, `target_department_id = NULL`; `transferred` already assigned to a human (including the previous owner) keeps state, assignee and target department | open Case `agent_id` = anchor | untouched |
| member→A | `agent_id = A`; state, assignee and target department unchanged | open Case `agent_id = A` | untouched |
| member→none | `agent_id` = anchor; `open` becomes `transferred` with `assignee_id = NULL`, `assigned_at = NULL` and `target_department_id` = the channel department; `transferred` keeps state, assignee and target department | open Case `agent_id` = anchor | untouched |

Personal conversations (`personal_owner_id` set) are excluded from this re-pointing: they stay with the
previous owner, with state, assignee and department unchanged. Offboarding the owner releases the channel and
leaves those personal conversations with the previous owner, inaccessible through the application.

When a re-point changes `assignee_id` or `assigned_at` (open and unassigned conversations moving to a member, or an
`open` conversation that loses its assignee), the conversation also publishes `assignment.changed` with
`{conversation_id, status, assignee_id, assigned_at, actor_id}`. A conversation already on the target (for example
a same-assistant `PATCH`, or `null→null` when the integration already points to the anchor, or a member-channel
conversation already assigned to a human when the owner changes) is not rewritten and publishes no event; the
integration still advances its version and records the audit, including a department change on `null→null`.
Closed conversations keep their old agent and Case. The auto-reopen on the next customer message only reuses a
closed conversation whose agent is still the channel's current agent: after a change that moves the pointer to
another assistant or to/from the anchor (`A→B`, `A→none`, `A→member`, `none→A`, `member→A`), the next customer
message opens a new conversation; a same-anchor owner change (`member→other member`, `none→member`, `member→none`)
leaves the closed conversation eligible and the next customer message reopens it to the channel's current active
owner (or unassigned when no active owner remains), as described in [`inbox.md`](../concepts/inbox.md) and
[`input-and-output.md`](../concepts/input-and-output.md) §9. The write always records one
audit row `action = integration_agent_changed`, entity `integration`, with the token/identity as actor and
`detail_json` carrying `previous_agent_id`, `agent_id` (both `null` for no assistant or a member owner),
`department_id` and `conversations_changed`; when `owner_actor_id` changes (set, replaced or released) it also
records `action = integration.owner_changed` with `previous_owner_actor_id`, `owner_actor_id`, `owner_kind`,
`previous_agent_id`, `agent_id`, `department_id` and `conversations_changed`. Every successful change publishes
one organization event `integration.updated` (`conversation_id = NULL`) with `integration_id`, `owner_kind`,
`owner_actor_id`, `previous_owner_actor_id`, `agent_id`, `previous_agent_id`, `department_id` and
`conversations_changed`.

The anchor stays hidden in the conversation JSON: for a conversation whose agent is the org anchor, `agent_id`,
`agent_name`, `agent_avatar_version` and `agent_avatar_border_color` come out `null` in the list, the detail and
the action responses, the Case list, detail and close responses also carry `agent_id: null`, and
`/analytics/conversations` maps the anchor's `by_agent` row to `agent_id: null` and `agent_name: null`.
`handback` and `reopen` document `409 conversation_without_assistant` for a conversation
without an assistant; the behavior is implemented together with the inbound routing.

## WhatsApp of the integration: pairing, state and disconnection

Three admin routes for the integration of `kind = "whatsapp"`. They talk to the corresponding EvolutionAPI instance
— the same one that receives the webhook.

| Operation | Route | Effect |
| --- | --- | --- |
| generate QR | `POST …/whatsapp/qrcode` | creates the instance in Evolution when it does not exist (reuses it when it does) and asks for the pairing |
| state | `GET …/whatsapp/state` | asks the live state and writes it in `connection_state` |
| disconnect | `POST …/whatsapp/disconnect` | logs the device out and writes `connection_state = disconnected` |

**Where the configuration lives.** The effective name of the instance is resolved in this order:
`config_json.evolution_instance_name` in the integration itself, else the name declared for the integration in
`[[evolution.instances]]`, else a derived name `poph-<integration id without hyphens>` — an integration created
without either (for example with `{}`) pairs and reports state under its derived name, with no migration. A
configured name must match `[A-Za-z0-9_-]{1,120}` (`422 invalid_instance_name`), be unique across all
integrations, declared names included (`409 instance_name_taken`), and names starting with `poph-` are reserved
for the integration that owns the derived name (`422 instance_name_reserved`). A collision answers
`409 instance_name_taken`, and `details.integration_id` is included only when exactly one distinct owner
conflicts and it belongs to the same organization; any conflict with another organization, any multi-owner
conflict (even when the requester participates) and a declaration carrying the same integration UUID under
another organization omit it. Updates exempt only the exact `(org, integration)` pair, never an integration
UUID alone.

**One distinct owner is required for external access.** An effective instance name must map to exactly one
distinct owner `(org, integration)` across declared channels and stored rows; a declaration plus a row for the
same `(org, integration)` is deduplicated and counts as one owner, while declared+declared, declared+stored and
stored+stored owners are ambiguous. The single-owner rule gates declared clients, runtime fallback, webhook
registration, pairing, QR, state, disconnect and any delete cleanup that would reach Evolution. Ambiguity fails
closed without calling Evolution or exposing a foreign identifier: admin operations (creating or editing with that
name, pairing, state, disconnect and delete cleanup that would reach Evolution) answer redacted
`409 instance_name_taken` (`details.integration_id` omitted), while the inbound Evolution webhook withholds the
channel and answers opaque `404`, without confirming whether the name exists. A failing ownership scan is not an
empty owner list: reading the stored integrations fails closed before provisioning or any Evolution call (admin
routes propagate the store error; inbound resolution withholds the channel), so an unreadable competitor is never
treated as absent. The scan is strict for WhatsApp owner rows: a reader/cursor failure or a malformed relevant
row (invalid organization, integration or assistant id, or invalid configuration JSON) fails closed; rows of
unrelated kinds are filtered by canonical kind before WhatsApp decoding and do not disable resolution.
Deleting an integration whose name is shared with a declaration may still skip Evolution cleanup
(`details.evolution: "skipped_declared"`) without any external call.
Creating the integration with this field provisions the instance in Evolution **through the API**
(`POST /instance/create`) before writing the record — if Evolution fails, the response is
`502 evolution_refused`/`503 evolution_unavailable` and nothing is
  written. Creating with a name whose provider instance already exists is accepted only after verifying the
  provider state is `close`/`closed`/`disconnected`; an open, connecting or unverifiable existing instance is
  refused with `409 conflict` (`details.field: "evolution_instance_name"`) and nothing is written, so a live or
  uncertain session from a failed cleanup cannot be adopted. The
address comes from `[evolution].url_base` and the key from `EVOLUTION_API_KEY` in the environment. Without them
there is no Evolution runtime: creating an integration or changing `PATCH` to bind a new or changed reusable
explicit `evolution_instance_name` is refused with `409 whatsapp_not_configured` and nothing is written, while
derived-name creation and already established bindings remain usable; the three WhatsApp routes answer
`409 whatsapp_not_configured` until the runtime exists. If a runtime exists but no client can be built for the instance,
they answer `503 evolution_unavailable` instead. No `[[evolution.instances]]` declaration is needed for pairing,
receiving or sending: the webhook, the output loop and the flow effects resolve the channel from the database
by org and effective instance name, with the derived webhook secret from `POPH_CIPHER_KEY` (HMAC-SHA256 under
the `poph/evolution/webhook/v1` label over org and integration, never stored). A declaration, when present,
overrides the instance name, secret and client, except that a stored explicit `evolution_instance_name` takes
precedence for the effective name; the superseded declared name is withheld from admin and inbound resolution,
and its signed state events do not update the row. State events must carry the instance that matches the row's
current effective instance, checked again in the state writer against a concurrent name change. Without the
cipher key and without a declared secret, receiving is off and the callback answers `401` (fail closed).

Every pairing registers the per-instance webhook (URL, secret header, `MESSAGES_UPSERT`,
`CONNECTION_UPDATE`, `QRCODE_UPDATED`) before asking for the QR, and startup re-registers every resolved
channel (`reconcile_webhooks`), which also heals a rotated `POPH_CIPHER_KEY` or a changed
`[evolution].webhook_base_url`. A registration failure at pairing time answers
`502 webhook_registration_failed` (`details.operation: "webhook"`, plus `details.evolution_status` when
Evolution gave one); when registration is not configured the pairing continues with
`inbound: "not_configured"`. Pairing applies the six instance settings (`rejectCall`, `groupsIgnore`,
`alwaysOnline`, `readMessages`, `readStatus`, `syncFullHistory`) and provisioned instances are created with
`groupsIgnore: true`.

**Errors shared by the three routes:** an integration that is not `whatsapp` →
`409 integration_not_whatsapp`; Evolution unreachable → `503 evolution_unavailable`; Evolution refusal →
`502 evolution_refused` (with `details.evolution_status`); unusable Evolution response →
`502 evolution_invalid_response`; QR or code absent from Evolution's pairing answer →
`502 evolution_without_qr`. Deleting a `whatsapp` integration resolves and cleans it under the pairing/rename
synchronization, logs the device out and deletes the instance before removing the row; a cleanup failure still
removes the row, and any reusable name is protected by the provider-state verification above.

**Pairing body** (optional): `{"number": "5511999998888"}` — 10 to 15 digits only, otherwise
`422 invalid_number` (`details.field: "number"`). With a number, the route deletes and recreates the instance
with that number and asks Evolution to connect with `?number=`, so Evolution can return the 8-character code;
when a number was sent and no code comes back, the response adds `"pairing_note": "unavailable"` and the QR
fields still apply. Without a number, the pairing is by QR only. Response:

```json
{
  "integration_id": "...", "instance": "loja",
  "state": "connecting", "connection_state": "awaiting_scan",
  "qrcode": { "base64": "data:image/png;base64,...", "code": "2@...", "count": 3 },
  "expires_at": null,
  "pairing_code": null,
  "phone": null,
  "inbound": "not_configured"
}
```

`phone` is the connected number in digits (`null` when unavailable) and `inbound` is `ready` when the
per-instance webhook is registered, `not_configured` when it is not (for example without
`[evolution].webhook_base_url`); the `state` route carries the same two fields. `expires_at` is **always
`null`**: Evolution v2 does not report the validity of the QR — it rotates on its own every
~20 s and `count` is the only sign that it changed. Whoever draws the QR asks for another when the customer takes
too long. With the device already connected (`state = open`), the route answers `qrcode: null` and does not ask for
the pairing again.

**State:** response `{integration_id, instance, state, connection_state, phone, inbound}`, with `state` in the
Evolution vocabulary (`open`, `connecting`, `close`) and `connection_state` in ours (`connected`,
`awaiting_scan`, `disconnected`; a value outside that vocabulary becomes `unknown`). A missing instance is not
an error: the route writes `disconnected` and answers `state: "close"`. `phone` is the connected number in
digits or `null`; `inbound` is `ready` or `not_configured` as above.

**Disconnect** is idempotent: an instance Evolution reports as missing or "is not connected" still ends the
call with `connection_state` written as `disconnected`. Response `{integration_id, instance,
connection_state: "disconnected", disconnected: true}`, plus `"already": "disconnected"` when the device was
already disconnected (no audit row is written in that case).

**Concurrency:** `qrcode` and `disconnect` require `If-Match` (428 without it, 412 `version_conflict` with an old
version), but they **do not raise the version**: `connection_state` is an execution state, not a configuration edit —
the same rule as the webhook. Whoever has the screen open may generate QR as many times as they want with the same
version; if someone else edits the integration in the middle, the next write gives 412.

**Secret:** the Evolution key goes only in the `apikey` header and appears in no response, log or error message —
the provider text is cleaned by the client (no key, no number/JID). The response brings no configuration nor secret.

**No CLI:** the CLI has no integration subcommand, so the parity of these routes is proven by HTTP only
(`crates/poph-server/tests/whatsapp_admin.rs`, with a fake Evolution).

## Variable document fields and documents of the org

The variable fields mark areas of a library PDF that a flow fills later. The template lives in `document_templates`
(one per org and file, migration 0047) and follows the file on delete.

| Operation | Route |
| --- | --- |
| Read fields | `GET /admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields` |
| Save fields | `PUT /admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields` |
| Preview | `POST /admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/fields/preview` |
| List documents | `GET /admin/v1/orgs/{org_id}/documents` |
| Show document | `GET /admin/v1/orgs/{org_id}/documents/{file_id}` |

**Fields document.** Both `GET` and `PUT …/fields` answer `{version, status, reason, signed, pages, fields, used_by}`
and send `ETag: "<version>"` with `Cache-Control: no-store`:

| Field | Type | Meaning |
| --- | --- | --- |
| `version` | integer | template version, starting at 1; changes on every saved edit |
| `status` | `ready` or `unsupported` | result of the PDF inspection |
| `reason` | `encrypted`, `damaged`, `not_pdf`, `too_many_pages` or `null` | why the PDF is unsupported |
| `signed` | boolean | the PDF carries a digital signature; filling it invalidates the signature |
| `pages` | `[{number, width, height}]` | display size of each page in points (CropBox intersected with MediaBox, already rotated); empty when unsupported |
| `fields` | array | `{key, label, type, page, x, y, w, h}` |
| `used_by` | `[{flow_id, name}]` | active flows and active executions that use this document |

**First read inspects.** When no template exists, `GET …/fields` runs `poph-extractor document-inspect` in the
isolated process (memory ceiling and time limit of `FileConfig`), stores the result with `fields: []` and version 1,
and returns it. The following reads return the stored template. A file that is not a PDF answers `status:
unsupported` and `reason: not_pdf` without starting the process. A missing blob is `404 not_found`.

**Field rules.** Each field has a stable `key` matching `[a-z][a-z0-9_]*` (generated from the label on creation and kept
across renames), a `label` trimmed of 1 to 80 characters, a `type` (`text` or `boolean`), a `page` from 1 to the page
count, and an area `x`, `y`, `w`, `h` in fractions of the displayed page from 0 to 1, origin at the top-left corner;
`w` and `h` are positive and the rectangle stays inside the page. At most 100 fields; keys are unique and labels are
unique case-insensitively. Violations answer `422 invalid_document_fields` with `details.field` and `details.reason`.

**Save.** `PUT …/fields` takes `{fields}` and requires `If-Match` with the version read before (`428
precondition_required` without it, `412 version_conflict` with an old version, both with `details.expected_version`
and `details.current_version`). Saving on an unsupported document answers `422 document_unsupported`. The write
records the `update` audit on `document_template` and answers the new fields document with the next `ETag`. A token
with read level receives `403`.

**Preview.** `POST …/fields/preview` takes `{fields, values}` (values in the form accepted by the fill command:
strings, booleans, or objects `{kind, value}` with `kind` `text`, `date`, `number`, `yes_no`, `mark`, `boolean` or
`blank`) and answers `application/pdf` generated by `poph-extractor document-fill` in the isolated process. It writes
neither a blob nor a template. A value that does not fit at the minimum font size answers `422 text_does_not_fit`
with `details.fields` listing the keys; an unsupported document answers `422 document_unsupported`; invalid fields
answer `422 invalid_document_fields`.

**Documents of the org.** `GET /admin/v1/orgs/{org_id}/documents` lists the PDF files of all agents of the org, ordered
by file id, with case-insensitive `search` over the file name and the agent name and cursor pagination (`limit`,
`cursor`, `next_cursor`). Each item is `{id, name, agent: {id, name}, status, version, fields: [{key, label, type,
page}]}`. A PDF never inspected has `status: ready`, `version: 0` and `fields: []`. `GET …/documents/{file_id}`
returns one item and answers `404` for a missing file, a file of another org or a non-PDF file.

**Delete blocked.** `DELETE …/files/{file_id}` refuses (`409 document_in_use`) a file referenced by an active published
flow or an active execution, with `details.flows` listing `{flow_id, name}`. Without usage the file and its document
template are deleted. The template is also removed by the foreign key cascade when the file is deleted.

**Authorization.** All routes need the org of the token (`403` for another org path, `404` for an id of another org or
agent); the reserved assistant is refused with `404`. A read-only token reads fields and documents; saving and preview
need write level. The POP Flow credential reads only `GET …/documents` and `GET …/documents/{file_id}`; on
`…/fields` and its preview it receives `403`.

**No CLI or MCP.** There is no new CLI command or MCP tool for document fields or the org document list; the
inventory marks them as exceptions, like the authoring routes.

## File content: library and attachment

Two routes deliver the **bytes** of the file. The other file routes deliver only metadata; without these, the Console
had no way to download or preview the file the agent may send to the customer nor the attachment of the test chat
history.

| Operation | Route |
| --- | --- |
| library file | `GET /admin/v1/orgs/{org_id}/agents/{agent_id}/files/{file_id}/content` |
| message attachment | `GET /admin/v1/orgs/{org_id}/agents/{agent_id}/test-chat/{conversation_id}/messages/{message_id}/attachments/{attachment_id}/content` |

**Response:** the raw bytes, with `Content-Type` from the stored MIME, `Content-Length`, `Content-Disposition` with
the sanitised name (`filename="..."` in ASCII and `filename*=UTF-8''...` with the original name), `ETag` and
`x-content-sha256` with the SHA-256 of the content, plus `X-Content-Type-Options: nosniff` and
`Content-Security-Policy: default-src 'none'; sandbox` — the browser executes nothing from the file. Image and PDF
come out `inline` (the Console shows them in place); the other formats come out `attachment`.

**Scope:** the whole path. A file is reached by org + agent + id; an attachment by org + agent + conversation +
message + attachment id. An id of another org, of another agent of the same org, of another conversation or
nonexistent answers `404 not_found` — the response does not confirm whether the record exists elsewhere.

**Blob read:** always through `poph_files::blob::read`, which validates the hash (64 lowercase hex) before touching
the folder and checks the size; the handler never assembles a path. A blob missing on the disk, an invalid hash or a
blob above the intake cap (`FileConfig::byte_limit`, 16 MB by default) become `404 not_found` with a generic message
— the real reason stays only in the log, never the blob path in the response.

**Metadata without an internal path:** the response of the metadata routes (`…/files` and `…/files/{file_id}`)
remains **without** `blob_path`; the CLI obtains the path by reading the local database itself (`poph file show`),
not the API.

**No CLI:** there is no subcommand that downloads over HTTP; the CLI reads the blob straight from the disk. That is
why the two routes are in the inventory as an exception, and the proof is the server test
(`crates/poph-server/tests/file_content.rs`).

## Routing between instances: map and reload

The map of which org lives on which instance is `cluster.toml` (PRD §12), **separate from `poph.toml`** and equal in
every instance. Format, validation and commands are in `docs/concepts/cluster.md`. Here only the contract of the reload route
stays.

`POST /admin/v1/cluster/reload` **requires a global token** (it is configuration of the installation, not of an org):
org token → `403 forbidden`; without a token → `401 unauthorized`. It has no body.

- **Rereads the file in the live process** (the path comes from `POPH_CLUSTER` or from the `cluster.toml` next to
  `poph.toml`) and swaps the map in use at once.
- **Invalid file → `400 invalid_cluster`**, with `details.problems` (one entry per problem, each one naming the key)
  and `details.file`; **the previous map stays in use**.
- **Missing file** goes back to single-instance mode (it is what the reload reflects).
- Response `200`:

```json
{
  "changed": true,
  "fingerprint_before": "5b0c…",
  "fingerprint_after": "0a91…",
  "before": { "mode": "cluster", "instance_id": "a", "default_instance": "b",
             "secret_configured": true,
             "instances": [{ "id": "a", "url": "http://127.0.0.1:7480", "local": true }],
             "orgs": { "org_01": "a" } },
  "after": { "…": "…" },
  "orgs_that_swapped": [{ "org": "org_01", "de": "a", "to": "b" }],
  "instances_added": ["b"],
  "instances_removed": []
}
```

- The **fingerprint** is stable: same map, same impression (the order of the file does not matter); an org moved to
  another instance changes the impression. It is what HR-50b compares between instances.
- The **shared secret** (`POPH_CLUSTER_SECRET`) is read on start-up; the response only says whether it is configured
  (`secret_configured`), never the value. Changing the secret requires restarting the process.
- The reload is **not** audited: it writes no org or customer data; the record is the start-up log and the response
  with before/after.

## Instance model settings and provider test (managed mode)

`GET` and `PUT /admin/v1/instance/model` and `POST /admin/v1/instance/model/test` are configuration of the
installation, not of an org: they **require a platform identity** (global token, or external identity with
`platform: true`). An org token answers `403 forbidden`; without a token the answer is `401 unauthorized`;
outside managed mode (`poph serve --managed`) all three answer `409 managed_mode_required`.

The effective model of the default `[llm]` endpoint is resolved per field as
**default < saved < poph.toml < environment variable** (`docs/reference/configuration.md`, managed mode).
A field coming from the file or the environment is **read-only** (`*_read_only: true`); the key is read-only
when the variable named by `llm.key_env` has a value. The key value is **never returned**: the responses only
carry `has_key` booleans, never the value, a prefix or a mask; it is also never logged, audited or written in
plaintext (saved only encrypted in `managed.json`).

### `GET /admin/v1/instance/model`

Response `200`:

```json
{
  "effective": {
    "url_base": "http://127.0.0.1:11434/v1",
    "model": "qwen3.5",
    "has_key": true,
    "url_base_source": "saved",
    "model_source": "saved",
    "key_source": "saved",
    "url_base_read_only": false,
    "model_read_only": false,
    "key_read_only": false
  },
  "saved": { "url_base": "http://127.0.0.1:11434/v1", "model": "qwen3.5", "has_key": true },
  "reload": { "state": "idle", "generation": 0, "reason": null }
}
```

- `effective` — value in effect, origin (`default`, `saved`, `file`, `environment`) and read-only flag for each
  field (`url_base_source`/`url_base_read_only`, `model_source`/`model_read_only`,
  `key_source`/`key_read_only`). `has_key` is true when an environment key or a saved key exists.
- `saved` — the saved settings from `managed.json`, or the pending candidate while a reload is applying
  (`has_key` is a boolean only).
- `reload.state` — `idle` (no reload yet), `applying` (candidate saved, server reloading; `generation` is the
  pending generation), `applied` (candidate confirmed and written) or `reverted` (candidate rejected; the
  previous settings remain and `reason` carries the sanitized cause). After `PUT`, the Console polls this route
  until `applied` or `reverted`; if the server does not answer within its own deadline, the screen shows the
  "server did not come back" state. `generation` increases on every accepted save; `0` when idle.

### `PUT /admin/v1/instance/model`

Body (JSON, cap 16 KiB): `{"url_base": "...", "model": "...", "api_key": "..."}`.

- `url_base` (required): `http://` or `https://` with a host. `model` (required): non-empty. Both are validated
  and compared with the effective value before anything is saved; the value must equal the effective value
  when the field is read-only.
- `api_key` (optional): **omitted or `null` keeps the saved key**; an **empty or blank string clears** the saved
  key; any other value replaces it. The key must be a valid HTTP header value (no newline or control
  characters). The key is never returned, logged or audited.
- **Read-only field:** changing a field that comes from `poph.toml` or an environment variable answers
  `409 read_only_field` with `details.field` (`url_base`, `model` or `api_key`) and `details.source`
  (`file` or `environment`), and saves nothing.
- **Invalid value:** `400 validation_error` with `details.field` and `details.reason` (URL parsing, pair,
  empty field or key header compatibility); nothing is saved or audited.
- **Reload in progress:** a second `PUT` while a candidate is still applying answers
  `409 reload_in_progress`.
- Accepted save: the candidate is validated and handed to the managed settings layer; the key is encrypted;
  the response `200` is the same shape as `GET` with `reload.state: "applying"` (the request answers before
  the shutdown that applies the candidate; the Console polls `GET`). The candidate is written to
  `managed.json` only when the restarted server confirms it, and the configured reload runs in the same
  process. If the layer rejects or cannot apply it, the previous settings stay and `reload.state` becomes
  `reverted` with the sanitized `reason`.
- Body errors (`400 invalid_request`, `413`) never echo the body. The write records a global audit row with
  action `update`, entity `instance_model`, entity id equal to the generation and empty details (no secret).

### `POST /admin/v1/instance/model/test`

Body (JSON, optional, cap 16 KiB; an empty body or `{}` tests the effective settings): every field is optional.
`url_base` and `model` absent use the effective values; `api_key` absent uses the effective key, an empty or
blank string sends no key, and any other value is sent as the candidate key. The candidate is **not** saved.
A non-JSON body answers `400 invalid_request` without echoing the body.

The route sends one short OpenAI-compatible `POST {url_base}/chat/completions` (`stream: false`, one user
message, one tool definition `ping`, small token limit). Rules:

- **Internal addresses are allowed** (loopback, private network, Ollama); there is no IP filtering, because a
  container reaches an Ollama on its own loopback.
- **Redirects are never followed:** a `3xx` answer becomes `state: "provider_error"` with `http_status` `3xx`
  and the target is not called.
- **Timeout:** the whole request (connect, answer and body) has a 10 s limit; expiry becomes `no_connection`.
- **The provider error body is never returned, logged or included in any field.** Only the stable state,
  the message, `tool_called`, `http_status` and a short safe `detail` come back.

Response `200`:

```json
{
  "state": "ok_with_tool",
  "message": "The model answered and can use tools.",
  "tool_called": true,
  "http_status": 200,
  "detail": null
}
```

Stable states:

| State | Meaning | `http_status` |
| --- | --- | --- |
| `ok_with_tool` | the model answered and called the tool | 2xx |
| `ok_without_tool` | the model answered without calling the tool | 2xx |
| `no_connection` | no answer: connection refused, DNS/TLS/network failure or the 10 s timeout | `null` |
| `key_refused` | the provider refused the key (HTTP 401 or 403) | 401/403 |
| `model_not_found` | the provider did not find or accept the model (HTTP 400 or 404) | 400/404 |
| `invalid_configuration` | invalid URL, empty model, invalid key header or no model settings to test | `null` |
| `provider_error` | any other status, including a `3xx` redirect | status |
| `invalid_response` | 2xx answer that is not JSON, has no choices or exceeded the response cap | status |

Messages follow the PRD R3 texts: `ok_with_tool` — "The model answered and can use tools.";
`ok_without_tool` — "The model answered but did not call the tool. Lookups in the knowledge base may fail.
Try another model."; `no_connection` — "No answer from this address. From a container, 127.0.0.1 is the
container itself." The other states carry their own English message; the Console maps the state code to its
i18n catalogue. The call records a global audit row with action `test`, entity `instance_model`, entity id
equal to the state and empty details (no secret).

## Update check

`GET /admin/v1/instance/update` is configuration of the installation, not of an org: it **requires a platform
identity** (global token, or external identity with `platform: true`). An org token answers `403 forbidden`;
without a token the answer is `401 unauthorized`. It works in single-instance and managed mode alike.

The background check runs inside `poph serve`: at most once per 24 hours it reads the fixed public release
file `https://github.com/vallewillian-source/pop-harness/releases/latest/download/update.json` with a plain
`GET` (`Accept: application/json`), no body and no identifying header or parameter; the timestamp of the
attempt is stored in `<data>/update-check.json` so a restart does not repeat it before the next day. A
network error, timeout or invalid file is silent and does not block boot or any route. `POPH_UPDATE_CHECK=false`
(or `[update_check] enabled = false`) turns it off; it is off by default when `auth.pop_auth = true`.

Response `200`:

```json
{
  "enabled": true,
  "current_version": "0.5.0",
  "latest_version": "0.5.1",
  "available": true,
  "urgent": false,
  "checked_at": 1797000000000,
  "notes": { "en": "Faster replies", "pt-BR": "Respostas mais rapidas" },
  "url": "https://github.com/vallewillian-source/pop-harness/releases/tag/v0.5.1",
  "command": "bash deploy/update.sh"
}
```

- `enabled` — whether the daily check is enabled in this installation; when false the remaining release
  fields are null or empty.
- `current_version` — the installed binary version (`poph --version`).
- `latest_version` — the last version read from the public release file; `null` before the first successful
  check. `available` is true when it is newer than `current_version`; `urgent` is true only when
  `available` is true and the release file marks it urgent.
- `checked_at` — instant of the last successful check, in milliseconds since 1970; `null` before the first
  one. `notes`, `url` and `command` come from the release file and are empty/null when absent.

## Routing between instances: forwarding

With the map of `cluster.toml` in force (HR-50a), a request for an org that lives on **another** instance is forwarded
to the owner, signed. From HR-50b on the map stopped being only a projection: an org outside `[orgs]` goes to
`default_instance`, and that is what the forwarding applies.

**What is forwarded:** `POST /webhook/evolution/{org_id}/{instance}` and every route
`/admin/v1/orgs/{org_id}/…`. **What always stays local:** `/healthz`, `/metrics`, `/openapi.json`,
`/admin/v1/cluster/reload`, `/admin/v1/instance/model`, `/admin/v1/instance/model/test`,
`/admin/v1/instance/update`, `/admin/v1/orgs` (without an org in the path, like creating/listing orgs) and
the Console
— none of them has an org in the path.

**Peer headers** (never present in a common client request):

| Header | Content |
| --- | --- |
| `x-poph-instance` | `instance_id` of whoever forwards |
| `x-poph-timestamp` | instant of the send, in Unix seconds |
| `x-poph-signature` | HMAC-SHA256 in hexadecimal |
| `x-poph-hop` | `1` in the first (and only) hop |
| `x-poph-map` | fingerprint **of the map** (without the local instance) of whoever forwards |
| `x-poph-nonce` | 16 random bytes in hexadecimal (32 characters), one per request |

Signed text, with the `POPH_CLUSTER_SECRET` key (lines separated by `\n`, without a line at the end):

```text
method
path+query
hex(sha256(body))
timestamp
instance
hop
nonce
```

- The original `Authorization` travels along: the org token keeps working **at the owner**, which checks the scope as
  always. An org token is never accepted on another instance because of the forwarding.
- Accepted window for the timestamp: **60 s** back and forward. The **nonce** is what makes each request unique: two
  identical requests in the same second both pass; the same nonce received again within 120 s is refused
  (`401 invalid_signature`) — replay protection, in the process memory (cap of 10,000 nonces; above that the memory
  is zeroed with a warning in the log). A nonce missing or outside the 32-hexadecimal format is `401
  assinatura_invalida`.
- `x-poph-hop > 1` → `421 forwarding_loop`. An org that does not belong to this instance according to the map, in a
  request that already arrived forwarded → `421 forwarding_loop`.
- `x-poph-map` different from the local map → `421 map_divergent`, with the two fingerprints in `details`. It is
  what prevents forwarding with outdated maps (loop through an old map).
- Owner down (connection refused, 5 s deadline to connect or 60 s to start answering) → `503 instance_outside`, with
  `details.instance` and `details.url`, without an internal path nor secret.
- The **response** of the owner comes back in streaming (status, headers and body), including the **SSE of the test
  chat**: the first event arrives without waiting for the end of the turn, and a client that disconnects cancels the
  turn at the owner (the forwarded request is abandoned). The **request body** is read whole before proceeding,
  because the signature uses its sha256; the cap is the one of the route itself (webhook 1 MB, test chat message
  24 MB, backup import 64 MB, the others 2 MB).
- `GET /admin/v1/orgs?cluster=true` (global token): besides the orgs of this instance, it queries the neighbours of
  the map in parallel (`/admin/v1/orgs`, with the `Authorization` of the caller, deadline of **2 s** per instance) and
  returns all of them in `items`, each with `instance`; `instances` brings `id`, `url`, `situation` (`local`, `ok` or
  `unreachable`) and how many orgs came from each one. An instance that is down appears marked and does **not** bring
  the list down. Without the parameter, the response is exactly the previous one (without `instances` and without
  `instance` in the items); with it there is no pagination (`limit`/`cursor` are ignored, `next_cursor` is `null`).
  An org token ignores the parameter and keeps seeing only its own org.
- `agents_active_count` (CF-03a): every item of the org listing brings that integer, in both forms (with and without
  `cluster=true`) and also in `GET /admin/v1/orgs/{org_id}` — it is how many agents of the org are with
  `status = active` (`inactive`/`archived` do not count; an org without an active agent returns `0`). The count of a
  page comes from **one** aggregate query (`org_id IN (…) GROUP BY org_id`), never from a query per row. In
  `cluster=true` the number comes in the payload of the instance that owns the org; an instance of a previous version
  that does not return the field yet appears with `0`.
- `/healthz` in cluster mode starts returning `instance_id` and `cluster_map_fingerprint` (additive; absent in
  single-instance mode) — it is what `poph cluster check --remote` compares between the instances.
- An instance that receives a request with any peer header without a shared secret configured answers `401
  assinatura_invalida`.

## Public document link (`GET /d/{token}`)

`GET /d/{token}` **is not part of** the administrative API: it needs no token, does not appear in the OpenAPI
(`/admin/v1/openapi.json`), stays outside the inventory above and the isolation and audit tests generated
from it, and has no CLI or MCP command (an exception like the authoring routes). It is the public route that
serves a customer document. The token is a random 256-bit value; only its SHA-256 hash is kept in
`document_links`, and the code never appears in the log. The configuration is `[documents]` (`public_base_url`
and `link_ttl_days`; see [`configuration.md`](configuration.md#public-document-links-documents)).

| Case | Answer |
| --- | --- |
| Valid link | `200` with the stored PDF bytes as `application/pdf` and `Content-Disposition: inline` with the attachment name. The object is read from the local blob or from the S3 media store on every access, with no server-side file cache; opening the same link again works, because the messenger preview also fetches it |
| Expired link, nonexistent token, missing attachment or removed file | the same short bilingual page (pt-BR and en-US; "Link unavailable" in English) with status `404`; same bytes in every case, without organization, token, attachment or hash in the body |
| Above the rate limit | `429` with `Retry-After` and the same unavailable page |

Every answer, success or unavailable, carries `Cache-Control: no-store`, `X-Robots-Tag: noindex`,
`X-Content-Type-Options: nosniff` and `Referrer-Policy: no-referrer`. The rate limit is a token bucket per
source origin (the client IP address; from a private proxy peer the last valid address of `X-Forwarded-For`
is used), 60 requests per minute. The route never falls back to the Console SPA: `/d/` and unknown subpaths
answer `404 not_found` in JSON.

## Public route outside the admin: Evolution webhook

`POST /webhook/evolution/{org_id}/{instance}` **is not part of** the administrative API: it uses no administration
token, does not appear in the OpenAPI (`/admin/v1/openapi.json`) and stays outside the inventory above and the
isolation and audit tests generated from it. Whoever authenticates is the webhook secret of each instance, in the
`X-Evolution-Webhook-Secret` header. An ambiguous effective instance name, or a failed or malformed relevant
ownership scan, withholds the channel and answers opaque `404` (the admin routes answer redacted
`409 instance_name_taken` for ambiguity and propagate store failures instead). Full behaviour in
`docs/guides/whatsapp-evolution.md`, section "Message intake".

## Matrix Application Service: the routes Synapse calls

These routes are **not** part of the administrative API: they use no org token, do not appear in the OpenAPI
(`/admin/v1/openapi.json`), are not in the inventory above and the Console never sees them. Whoever calls them is
Synapse, on the other side of the Application Service.

| Method | Route | What it is |
| --- | --- | --- |
| PUT | `/_matrix/app/v1/transactions/{txnId}` | batch of events of a room (it is the path of the attendant answer) |
| GET | `/_matrix/app/v1/users/{userId}` | "is this user yours?" |
| GET | `/_matrix/app/v1/rooms/{roomAlias}` | "is this alias yours?" |
| POST | `/_matrix/app/v1/ping` | existence of the service (Synapse does not use it today) |

The same four routes also answer without the `/v1` (`/_matrix/app/transactions/…`), at the root (`/transactions/…`)
and with the `/matrix` prefix in front (`/matrix/_matrix/app/v1/…` and `/matrix/_matrix/app/…`), for compatibility
with an old registration.

The prefix exists because the Application Service registration in the development Synapse — and the production one,
which it reflects — points at a base with `/matrix`, and Synapse calls `<url>/_matrix/app/v1/…`: without those routes
the delivery answered `404` and the attendant answer never reached the customer (defect found in the acceptance,
MX-31). Both families answer the same — same `hs_token`, same idempotency by `txnId`, same `200`/`503` — and **the
Synapse registration does not change**.

- **Authentication:** `Authorization: Bearer <hs_token>` (`POPH_MATRIX_HS_TOKEN`), compared in constant time. Without
  a header, without `Bearer` or with an empty token → `401 unauthorized`; different token → `403 forbidden`. The token
  never appears in a response, log or error.
- **Module off** (`[matrix]` absent or `enabled = false`, or no receiver injected) → `404 not_found` on the four
  routes, and not the Console page.
- **Response contract of the transaction** (measured in the MX-02 spike): any non-2xx response marks the Application
  Service as down in Synapse, which starts resending with waits of 2 s, 4 s, 8 s… up to 512 s. That is why:

| Situation | Response |
| --- | --- |
| transaction processed | `200 {}` |
| transaction already processed (same `txnId`) | `200 {}` without reprocessing |
| body above 1 MiB, invalid JSON or without `events` | `200 {}` without processing (never `413`/`400`) |
| our transient error (database unavailable) | `503 matrix_unavailable` — Synapse resends |
| token missing or wrong | `401`/`403` (configuration error, it goes away when the token is fixed) |

- **Idempotency:** the memory of processed `txnId`s is per process, FIFO and limited to 4096 entries
  (`CAP_DEFAULT_TRANSACTIONS`). A transaction is marked **only after** it is processed, so one of our failures is never
  "remembered" as done. If the memory forgets an old transaction, the worst case is reprocessing (the write of the
  attendant answer is idempotent by `event_id`).
- **Body size:** the cap is applied on the read (1 MiB), not by `axum`, precisely so as not to answer `413` to
  Synapse.
- **What is wired in this delivery:** receiving, authenticating, validating, deduplicating and delivering the events
  to whoever wires the module (MX-17/MX-18 do the classification and the write; MX-20 wires it into `poph serve`).

### Wiring in `poph serve`

With `[matrix] enabled = true` and the two tokens in the environment, the server brings the module up on its own
start-up (`matrix_beginning::start`, called by `serve_in`): message loop (MX-14), state loop (MX-15), Application
Service receiver (MX-16) with the delivery of the attendant answer (MX-18) and the `poph_matrix_*` metrics (MX-26).

| Situation | What happens |
| --- | --- |
| `[matrix]` absent or `enabled = false` | no task of the module, no `poph_matrix_*` and the Synapse routes in `404` |
| module on without `POPH_MATRIX_AS_TOKEN`/`POPH_MATRIX_HS_TOKEN` | the module does **not** start, the log says `token_ausente` and the server serves normally (routes in `404`) |
| Synapse down on start-up | the server starts and serves; the module stays degraded and retries (probe every 30 s, wait doubling up to 60 s) |
| org turned off in `matrix_orgs` (API of MX-22 or CLI) | the work of that org stops until the next cycle, without restarting the process |
| `Ctrl-C` | the loops finish what they are doing (10 s deadline) before the process leaves; nothing pending is lost |

The state of the connection with Synapse is not published in `/metrics` in this delivery. It stays in the `State`:
`matrix_connected()` returns `Some(true)` (connected), `Some(false)` (degraded, the server keeps serving and the loops
retry) or `None` (module off in this instance). It is what the administrative API of MX-22 reads as "connected".

## Matrix module API: org state and spaces per department

These routes are part of the administrative API (`/admin/v1`) and of the OpenAPI. An org token operates only its own
org (token of org A on a route of org B → `403`); without a token it is `401`; a nonexistent org is `404`. **None of
them changes the configuration of the homeserver** — that is `poph.toml` + environment. **They answer even when
`[matrix]` is absent or `enabled = false` in this instance**: they read and write the per-org state, and `connected`
is `null` because there is no module talking to Synapse. The Inbox does not need them; see [`inbox.md`](../concepts/inbox.md).

The same operation is in the CLI, without a token and without a server (`--offline --org <org>`, MX-23):
`poph matrix state`, `poph matrix enable`, `poph matrix disable`, `poph matrix space` and `poph matrix space
disable`. That is why the CLI column of the five routes is `yes`.

### `GET /admin/v1/orgs/{org_id}/matrix`

State of the module in the org, with `ETag` equal to the `updated_at` of the row:

```json
{
  "org_id": "org_…",
  "enabled": true,
  "enabled_at": 1795300000000,
  "updated_at": 1795300000000,
  "connected": true,
  "backlog": { "messages": 12, "oldest_seconds": 340 },
  "pending_failures": 1,
  "last_failure": "formato_invalido"
}
```

| Field | What it is |
| --- | --- |
| `enabled` | `matrix_orgs.enabled`: the module works this org |
| `enabled_at` | backfill cut (only what was written after it is mirrored); `null` if the org never turned it on |
| `updated_at` | last change of the row — it is the value of the `If-Match` |
| `connected` | probe of the instance against Synapse: `true` connected, `false` degraded, `null` module not configured here |
| `backlog.messages` | messages written after the cursor and not mirrored yet (same filter as the loop: only `user`/`assistant`) |
| `backlog.oldest_seconds` | age of the oldest of them; `0` when there is none |
| `pending_failures` | rows of `matrix_failures` of the org |
| `last_failure` | short reason (≤ 64 characters) of the most recent failure, or `null` |

No phone, customer text or token appears here: they are ids, states, numbers and the short code of the error.

### `PUT /admin/v1/orgs/{org_id}/matrix`

Body `{"enabled": true}` or `{"enabled": false}`, with a mandatory `If-Match` (`updated_at` read in the `GET`).
Returns the same JSON as the `GET`.

| Situation | Response |
| --- | --- |
| without `If-Match` | `428 precondition_required` |
| `If-Match` different from the current `updated_at` | `412 version_conflict` |
| turn on | writes `enabled = 1` and a new `enabled_at` (the backfill cut) |
| turn off | writes `enabled = 0`, **preserves** `enabled_at`, deletes no room nor space |
| repeat the same request with the current `If-Match` | `200`, without changing `enabled_at` (idempotent) |

The write records an audit (`action: update`, `entity: matrix`). The effect on the loops is in the next cycle:
turning it off does not abort the item in flight.

### `GET /admin/v1/orgs/{org_id}/matrix/spaces`

Lists the spaces per department: `{"items": [{"department_id", "department_name", "space_room_id", "alias", "origin",
"created_at", "updated_at"}]}`. `origin` is `auto` (the module created the space) or `linked` (it already existed in
Element and was linked to the department). In a linked space, the `alias` is the name of the department **for the
module**; whoever gave the alias in Element was the operator.

### `PUT /admin/v1/orgs/{org_id}/matrix/spaces`

Body `{"department_id": "…", "space": "!room:server" | "#alias:server" | null}`:

- `space` absent or `null` → the module **creates** the space of the department through the alias
  `#dep_<id do department>:<server>` and writes name, topic and the event `with.sofacoding.department`;
- `space` with an id (`!…`) or alias (`#…`) → **links** a space that already exists, checking that the Application
  Service bot (`@<prefix>_as_bot`) is a member **and** has power to write `m.space.child` (the `state_default` of the
  space, 50 in the Matrix default). If either is missing, the response is `409 conflict` with the instruction of what
  to do in Element (invite the bot and give it power 50); nothing is written.

Repeating the `PUT` of the same department returns the same space (the alias is the lock; there is no second space).
Department of another org → `404`. Space that is neither an id nor an alias → `400 validation_error`. Synapse down →
`503 synapse_unavailable` (trying again solves it). Storage failure → `503 matrix_unavailable`. Module not
configured in this instance → `409 matrix_disabled`.

### `DELETE /admin/v1/orgs/{org_id}/matrix/spaces/{department_id}`

Turns the space of the department off. **Nothing is deleted in Synapse**: the space keeps existing in Element and so
do the rooms. What happens, exactly:

1. the `matrix_spaces` row of that department leaves;
2. the rooms of the org registered in that space have `matrix_rooms.space_room_id` zeroed (`rooms_forgotten` in the
   response) — the module forgets that they are in the space;
3. the conversations keep existing and **do not** leave the space in Element; the `join_rules` of the room also stay
   as they are;
4. the effect is reversible: the next change of a conversation of that department puts the room back into the space
   (MX-15), and the alias takes the module to the **same** Element space — without creating a second one.

Without a stored space the `DELETE` answers `200` with `removed: false` (it is idempotent). Department nonexistent or
from another org → `404`. The write records an audit (`action: delete`, `entity: matrix_space`).

## Flows released to the agent

Which flows of the org each agent may use. The flow belongs to the organisation; the agent only has the permission.
Releasing or removing is the whole list at once.

- `GET /admin/v1/orgs/{org_id}/agents/{agent_id}/flows` → `200` with `{"items": [{"id", "slug", "name", "status"}],
  "next_cursor": null}`, in `slug` order. Without pagination (the cap is 20).
- `PUT /admin/v1/orgs/{org_id}/agents/{agent_id}/flows` with body `{"flow_ids": ["…"]}` swaps the whole list in a single
  write. Response `200` with `{"agent_id", "version", "added", "removed"}`: `added` and `removed` are the flows that
  entered and left (`id`, `slug`, `name`, `status`), and `version` is the new version of the agent.

| Situation | Response | Effect |
| --- | --- | --- |
| without `If-Match` (in the `PUT`) | `428 precondition_required` | nothing changes |
| `If-Match` different from the current version of the **agent** | `412 version_conflict` | nothing changes |
| more than 20 flows in the list | `409 max_flows_per_agent` | nothing changes |
| flow of another org, or id that does not exist | `404 not_found` | nothing changes |
| agent of another org or nonexistent | `404 not_found` | nothing changes |
| token of another org | `403 forbidden` | nothing changes |
| successful `PUT`, list equal to the previous one | `200` | agent version +1; audit `agent_flows_update` |

- A flow id that is not a UUID v7 → `400 invalid_id`. A body without `flow_ids` → `400 invalid_request`.
- Each successful `PUT` writes one audit row (`agent_flows_update`, entity `agent`) with the author of the token. The
  body of the list does not enter the audit.
- An `inactive` agent keeps accepting the permission.
- Repeating the same id in the list counts once.
- The agent version rises on every swap, so whoever read the list before and tries to write afterwards receives `412`
  and reads again. There is no "release to all" (open decision in PRD §15).

Proofs: `crates/poph-server/tests/agent_flows.rs` (end to end, with a temporary server and database). The coverage
lists of `crates/poph-server/tests/api.rs` (OpenAPI, audit, org isolation and API documentation) also know the two
routes.

## Flows: script, publication and revisions

Routes under `/admin/v1/orgs/{org_id}`, with the org token (`401` without a token, `403` on the path of another org).
The flow belongs to the organisation; the agent only has the permission to use it (section "Flows released to the
agent"). The CLI has no commands for this yet: they enter in FX-31.

| Route | What it does |
| --- | --- |
| `POST …/flows/validate` | Compiles the script (`{"source": "…"}`) and returns `valid`, the IR, the `diagnostics` (code, severity, message, line and column) and the department `resolutions`. It writes nothing. A script with an error comes out as `200` with `valid: false`: validating does not refuse |
| `POST …/flows/format` | Returns the script in canonical form (`{"source"}`). Script that does not compile: `422 invalid_flow` |
| `POST …/flows/authoring/project` | Projects the script (`{"source"}`) without writing anything. Returns `version` (projection contract), `status` (`valid`, `invalid` or `stopped`), `digest` (SHA-256 of the exact source), `source`, the typed `ir` (`null` when invalid), the `anchors` (`path`, `kind`, `id` and byte/line/column span of each declaration), the `spans` (`path`, `kind` and byte/line/column span of every authorable node) and the `diagnostics` (code, severity, message, line, column and editor path). A script over the source limit answers `200` with `status: stopped` and the `stop` block, keeping the source and the digest |
| `POST …/flows/authoring/lower` | Applies visual edits without writing anything. Takes a kept `source` with its `digest` and ordered `edits` (`set`, `insert`, `remove`, `move`, `rename`), or a fresh typed `document` with `schema_version` 1. Returns `status` (`valid`, `invalid`, `rejected` or `stopped`), the candidate `source` and `digest`, the typed `ir` when valid, `spans`, `anchors`, `diagnostics`, structured `issues` and the `semantic_equality` proof. A stale digest is `409 base_digest_mismatch`; unknown schemas and documents that are not the IR are `400`. A rejected edit returns the unchanged base source |
| `POST …/flows/authoring/simulate` | Runs a bounded typed conversation against a draft without writing anything. Body: `source`, `digest` (mismatch is `409`), up to 50 typed `actions` and an optional `stop` block. Returns the typed `timeline`, `visited` ids, `missing` fields, `candidates`, synthesized `output`, effect intents and the final `state`; the context is always synthetic. It writes no Case, execution, effect or delivery record |
| `GET …/flows` | List of the org, `?status=active\|inactive`, `?limit`, `?cursor` (`items`, `next_cursor`) |
| `POST …/flows` | Creates the flow from the script, `{"source", "publish"}`. `publish` default `false` (draft only); with `true`, publishes revision 1 in the same call. `201` with `draft_source` and `revision` (`null` without publishing) |
| `GET …/flows/{flow_id}` | Detail: flow, `draft_source` and `revision` (summary of the revision in force today; `null` if it never published) |
| `PATCH …/flows/{flow_id}` | Requires `If-Match` (version of the flow). Changes `name`, `description`, `status` (`active` or `inactive`) and `source` (the draft, which may stay invalid: only publishing requires a good script). Only what comes in the body changes |
| `DELETE …/flows/{flow_id}?force=` | Deletes. With an active service and without `force=true`: `409 conflict` with `details.active_runs`, nothing deleted. With `force=true`: abandons the active executions, deletes and returns `abandoned_runs`. It does not require `If-Match` |
| `POST …/flows/{flow_id}/publish` | Requires `If-Match` (version of the flow). Optional body `{"source"}`; without a body, publishes the draft. Returns `201` with `revision`, `version` and `warnings` |
| `GET …/flows/{flow_id}/revisions` | Revisions in number order. `?cursor` is the number of the last revision of the previous page |
| `GET …/flows/{flow_id}/revisions/{number}` | One revision, with the published text, the IR, the hash and the resolutions |
| `GET …/flows/{flow_id}/diff?of=&to=` | Sentences of what changed between two revisions and, for each one, `active_runs` (how many services are in it now) |
| `GET …/flows/{flow_id}/preview?step=` | The prompt block the agent would see in that step (default: the start step), with the revision used |
| `GET …/flows/{flow_id}/runs` | Recent executions of one flow, newest first and bounded to 50 per page. `?status=active\|completed\|abandoned\|failed`, `?revision=` (revision id or number), `?limit`, `?cursor` (`items`, `next_cursor`). Only rows whose `(organization, flow, revision)` link resolves are returned, and that exact revision supplies the number and the graph used to validate `current_node`. A cursor from another flow or tenant answers `400`; a cursor to a run of a Case outside the actor visibility answers the same `400` as an invalid cursor; a revision of another flow answers `404` |
| `GET …/flows/{flow_id}/runs/{run_id}` | One run with its Case, flow, exact immutable revision (id, number and source hash), state and timestamps, the visited step/action/decision ids plus `visited.components` (the `send_document` components passed through, omitted when none), and bounded pages of the redacted timeline and of the typed effect outcomes (`?limit`, `?event_cursor`, `?effect_cursor`; `events` and `effects` each carry `items` and `next_cursor`). A verified `send_document` effect carries its full key (`component:<id>:<16 hex>`), `component`, the delivery `mode` once sent (`file` when the delivery record carries the filled document, `link` when it carries the `/d/…` message; resolved from the conversation delivery record and omitted when not found) and, on failure, a closed `reason` code (`text_does_not_fit`, `no_file_output`, `no_public_base_url`, `attempts_exhausted`, `effect_unavailable`, `delivery_failed`); the same `component`/`reason` projection appears on its timeline effect references. Every graph id and effect key/kind is checked against the immutable revision; `current_node` and effect keys without a declaration are omitted, as is every `actor_ref`. It projects only enumerated safe fields: no field values, freeform result or reason, effect payload or recipient, document-link code, external peer or unverified identifier. Events and effects are read by organization, Case and execution; a run of another flow or organization, or of a Case outside the actor visibility, answers the same `404` as a missing run |

Rules:

- Publishing with an old `If-Match` answers `412` before compiling. A script with an error answers `422
  fluxo_invalido` with the list of diagnostics. In both cases, nothing is written. Without `If-Match`: `428`.
- Two publications with the same version: one wins and the other takes `412`, without a leftover revision.
- A published revision does not change. Publishing again creates the following revision, and the previous one stays
  identical (text and IR).
- The publication only passes with the script clean in the compiler and in the semantic validation. The department
  names cited in the script are resolved to the id on publication and stay written.
- Audit: `flow_create`, `flow_update` and `flow_delete` on each write; the publication writes `flow_publish` in the
  same transaction as the revision.

Proofs: `crates/poph-server/tests/flows_api.rs` (validate, format, create, isolation, publish with the refusals,
revision 2 with 1 identical, diff with the count of active services, deletion with `force`, cap),
`crates/poph-server/tests/pop_flow_simulation.rs` (bounded simulation, no writes) and
`crates/poph-server/tests/pop_flow_runs.rs` (stable descending pages, status and revision filters, exact revision,
redaction, tenant and run/flow mismatch).

### Authored publication

The POP Flow editor does not call `POST …/flows/{flow_id}/publish`: it submits the reviewed draft, with its
stable operation key, through the authored family below. All three routes are under
`/admin/v1/orgs/{org_id}` and take the same authorization as the rest of the flow routes.

| Route | What it does |
| --- | --- |
| `POST …/flow-publications` | Publishes the reviewed source. Body: `operation_id` (stable UUID chosen by the author, stored in its canonical hyphenated lowercase form), `digest` (SHA-256 of `source`, 64 hexadecimal characters) and `source`, plus either `flow_id` (an update, with `If-Match` carrying the flow version) or `create: true` with the unique `slug` of the script. `If-Match` is required only on updates. Returns `201` with the stored receipt; an exact replay with the same key and the same operation input returns `200` and the same receipt byte for byte |
| `GET …/flow-publications/{operation_id}` | The stored receipt of that operation, scoped to the organization and to the actor that made it: another actor or another organization gets `404` |
| `PATCH …/flow-publications/status/{flow_id}` | Requires `If-Match`. Body `{"status": "active"}` or `{"status": "inactive"}`: changes the activation status and nothing else |

The receipt carries `operation_id`, `outcome` (`created` or `updated`), `flow` (id, slug, name, description,
status, version and current revision), `revision` (immutable summary: id, number, schema version, source hash,
publication time and author), `digest`, `actor` and `warnings`.

Rules:

- The receipt, the revision, the catalogue metadata (name and description from the reviewed script), the flow
  version and a single `flow_publish` audit row are committed in one transaction. Creation is explicit: without
  `flow_id` and without `create: true` the request answers `400`.
- The receipt and the `flow_publish` row carry the Harness classification of the actor: `human` with `user:<sub>`
  for an external identity and `admin_token` for an administrative token.
- Replaying the same operation key with the same operation input yields one revision and one audit event. The
  operation input is the create intent, the flow, the slug, the source, the digest and the `If-Match` version of an
  update; a new version under the same key is a different operation. Reusing the key with a different input answers
  `409 publication_key_reused`; a `digest` that does not match `source` answers `409 digest_mismatch`. Both write
  nothing. The receipt is consulted before any condition that changes, so a replay after the flow reached
  `max_flows_per_org` still returns the stored receipt.
- The organization flow quota is arbitrated inside the publication transaction and only for new creations: two
  concurrent creations cannot both take the last slot, and a publication that already has a receipt never counts
  again.
- The receipt belongs to the tenant and the actor and survives the deletion of the flow: a retry after
  `DELETE …/flows/{flow_id}` returns the stored receipt and does not recreate the deleted flow.
- An update whose script changes the flow `slug` answers `409 flow_slug_changed`; nothing is written.
- Two genuine publications from the same version fence on the flow version: one wins and the other takes `412`,
  with no leftover revision.
- An execution keeps the revision it started with: publishing a new revision does not move active Cases.
- The status mutation commits the status, the flow version and the `flow_update` audit row in one transaction, and
  answers the version and the status it wrote. A failed audit rolls the change back.

Proofs: `crates/poph-server/tests/pop_flow_publication.rs` (creation, replay, key reuse, digest mismatch,
concurrent fence, changed slug, active Case pinned to its revision, status-only mutation and actor/tenant scope).

## Cases: reading and human actions

The Case is the record of a service. It and the flow executions that run in it stay readable even after being closed.

### Reading

- `GET …/cases`: filters `status` (`open` or `closed`), `agent` (id), `channel` (for example `whatsapp`), `since`
  (instant in milliseconds since 1970), `limit` (1 to 200, default 50) and `cursor`. The cursor is the id of the last
  Case of the page. Invalid filter: `400 validation_error` with the field.
- `GET …/cases/{case_id}`: the Case with the executions, the steps of each execution with the fields already
  answered (it is what the attendant sees inside the Case) and the flows released to the agent. Abbreviated form:

```json
{
  "id": "…", "conversation_id": null, "agent_id": "…", "channel": "whatsapp", "status": "open",
  "version": 3,
  "executions": [{
    "id": "…", "flow_id": "…", "revision_id": "…", "status": "ativa", "current_node": "collection",
    "steps": [{ "node_id": "collection", "status": "parcial", "data": { "name": "…" } }]
  }],
  "permissions": { "flows_released_to_agent": [{ "id": "…", "slug": "…", "name": "…", "status": "active" }] }
}
```

  The detail brings neither the text of the customer messages nor the effects sent. It reads up to 500 executions.
- For a Case of a conversation whose agent is the reserved `no-assistant` anchor, `agent_id` is `null` in the
  list, detail and close responses; ordinary Cases keep the assistant id.
- `GET …/cases/{case_id}/events`: timeline in `seq` order. The cursor is the `seq` of the last event. It brings only
  the engine metadata (key, type and node).

A Case of another org or nonexistent answers `404` on the three routes. A token of another org answers `403`.
The visibility of the linked conversation applies to Cases: `GET …/cases` filters a Case of a conversation the
actor cannot see **before pagination**, and detail, events, flow-run actions, execution abandon and close answer
`404` instead of exposing it; the flow-run list filters it out and the flow-run detail answers `404`. A hidden
Case answers with the same missing-Case body as a nonexistent Case, and a hidden flow run with the same
missing-execution body as a nonexistent run, without echoing the linked conversation id; a hidden flow-run cursor
behaves like an invalid cursor (`400`). A standalone Case with no linked conversation stays visible. For channels
without a member owner, the existing department rule still shows Cases transferred to a department to its
department members and assignee; a member-line conversation stays private to its channel owner and current
assignee. The conversation mutation routes (`transfer`, `close`, `reopen`, `assign`, `read`, `takeover`,
`handback` and the human message) also answer `404` before any state change for a conversation outside the
visibility of §2 of [`inbox.md`](../concepts/inbox.md).

### Human actions of the attendant
All of them require `If-Match`. The first three also require `idempotency_key`. Repeating the same key creates no
execution, event or new effect, and returns what the first call did (with `repeated: true` on the opening).

| Route | Body | `If-Match` is the version of | Situation | Response |
| --- | --- | --- | --- | --- |
| `POST …/cases/{case_id}/flow-runs` | `{"flow_id", "idempotency_key"}` | the Case | opens a flow released to the agent, without the Jev | `201` (opened) or `200` (repeated key) |
| `POST …/flow-runs/{run_id}/actions` | `{"action", "fields", "idempotency_key"}` | the execution | the attendant executes an action of the current step; the action stays with actor `attendant` and the token id in `actor_ref` | `200` with the execution |
| `POST …/flow-runs/{run_id}/abandon` | `{"reason", "idempotency_key"}` | the execution | stops the execution where it is; it generates no effect | `200` with the execution |
| `POST …/cases/{case_id}/close` | without a body | the Case | closes the conversation (when there is one) and the Case; the active execution goes to `abandoned` with reason `atendimento_encerrado` | `200` with the Case |

| Situation | Response |
| --- | --- |
| without `If-Match` | `428 precondition_required` |
| `If-Match` different from the current version (a race with the agent, for example) | `412 version_conflict`; nothing is written |
| Case closed | `409 case_closed` |
| flow not released to the Case's agent | `403 flow_not_allowed`; no execution is opened |
| flow without a published revision | `409 conflict` |
| there is already an active execution in the Case | `409 execution_active` |
| action that only the agent may make | `409 invalid_action` |
| empty key or fields that do not match the step | `400` |
| `close` repeated after closing | `409 case_closed` (it has no key: there is no repetition to return) |

- `close` without a linked conversation (conversation deleted by retention) closes only the Case, with the same reason
  as the closing through the conversation.
- The repeated key is checked before the version: resending an action that already passed does not become `412`.

Proofs: `crates/poph-server/tests/cases_read.rs` (filters, cursor, Case of another org, events, answered fields
inside the Case, closed Case readable) and `crates/poph-server/tests/cases_actions.rs` (Case closed, flow not released,
attendant × agent race, restricted action, key repetition, `close` with and without a conversation, isolation).
## Operational summary of the service desk

`GET /admin/v1/orgs/{org_id}/analytics/operational-summary?from=<ms>&to=<ms>` answers with the
counters the Console home reads, in one round trip and without walking Cases one by one:

```json
{
  "open_cases": 2,
  "closed_cases": 1,
  "open_conversations": 2,
  "avg_resolution_ms": 5400000.0,
  "active_flow_nodes": [{ "node_id": "aprovacao_orcamento", "count": 1 }]
}
```

| Field | Rule |
| --- | --- |
| `from`, `to` | Window in milliseconds since 1970. Both required. `to` is exclusive. |
| `open_cases` | Cases with `status = 'open'` and `opened_at < to`. The start of the window does not cut them: an open Case is open now, whatever window is asked. |
| `closed_cases` | Cases with `status = 'closed'` and `closed_at` inside `[from, to)`. |
| `open_conversations` | Conversations with `status` `open` or `transferred`. A transferred conversation is still being handled. |
| `avg_resolution_ms` | Mean of `closed_at - opened_at` over the Cases counted by `closed_cases`, as a float in milliseconds. `null` when the window has no closed Case. |
| `active_flow_nodes` | Flow runs with `status = 'active'` on Cases that are `open` and were created before `to`, grouped by `current_node`. Always a list, empty when nothing is running, ordered by `count` descending and then by node id. |

An empty org answers zeros, `avg_resolution_ms` `null` and an empty list — never an error and never a
partial number. A Harness failure answers an upstream error, not zeros.

Errors: `from` or `to` missing or not an integer, and `from >= to`, answer
`422 validation_error` with `details.field`; `from >= to` carries
`reason = "from must be before to."`. Org that does not exist answers `404`, a token from another
org answers `403`, and no token answers `401`.

Two indexes carry the read (migration `0017_analytics_operational_summary`): `cases (org_id, status,
closed_at)`, for the closed window and its average, and `flow_executions (org_id, status, current_node)`,
for the active runs grouped by node. The open count reuses `cases (org_id, status, opened_at)` and
the conversation count reuses `conversations (org_id, status, updated_at)`.

Proofs: `crates/poph-server/tests/analytics_summary.rs` (empty org, window with Case open before and
after `to`, closed inside and outside the window, mean of two closed, active runs per node with a
finished run left out, two orgs isolated, the six invalid windows with field and reason, `401`, `403`
and `404`) and the isolation case of `crates/poph-server/tests/org_isolation.rs`.

CLI parity: it does not exist yet; it enters in FX-31.

## Token usage by organization

`GET /admin/v1/orgs/{org_id}/usage/tokens?from=<ms>&to=<ms>` requires an organization or global bearer token and an existing organization. Both integer epoch-millisecond bounds are required; the interval is `[from, to]` over `turns.started_at`. Invalid bounds return 422, unauthorized requests 401, another organization's token 403, and a missing organization 404.

The response contains `total_input_tokens`, `total_output_tokens`, `total_cost_micros` and `turn_count`, plus `by_agent` and `by_day` arrays. Each agent entry has `agent_id`, `input_tokens`, `output_tokens` and `turn_count`; a null agent is included and sorted last. Day entries contain `date` (UTC, YYYY-MM-DD), `output_tokens` and `turn_count`, ordered by date. Empty periods produce zero totals and empty arrays. Counts refer to turns, not model calls; retained history may be incomplete. The queries share a read snapshot. Migration 0018 indexes `turns(org_id, started_at)`.


### Conversation analytics

`GET /admin/v1/orgs/{org_id}/analytics/conversations` requires an organization token and
`from` and `to` in epoch milliseconds, selecting `[from, to)`. It uses the first message
timestamp, or conversation creation when no message exists. Optional `agent_id` and `channel`
filter the whole result; empty values do not filter. `tz_offset_minutes` defaults to zero and
must be between -840 and 840; it changes daily grouping only.

The response contains `summary`, `by_day`, `by_agent`, and `by_channel`. Counts separate open,
transferred, and closed statuses. The message average excludes conversations with no messages
and counts all retained messages per selected conversation. The Case rate is the fraction of
selected conversations linked to a Case. Both are null without a denominator. Agent names
reflect the current record. All blocks are read from the same database snapshot. Retention can
change message counts and the earliest message available.

### SLA analytics

`GET /admin/v1/orgs/{org_id}/analytics/sla` returns age buckets and the most idle open Cases. `to` is required in milliseconds; only Cases opened before it are included. `now` defaults to the server clock. `limit` defaults to 20 and accepts 1 through 100. `age_bounds_minutes` defaults to `60,240,1440,2880,4320,10080` and accepts up to 16 strictly increasing positive integers. Buckets are lower-inclusive and upper-exclusive, with negative ages in the first bucket.

Each stale item provides `case_id`, `conversation_id`, `channel`, `peer`, `client_name`, `current_step_key`, `age_ms`, and `idle_ms`. The last activity is the latest Case event, falling back to opening time. The active flow supplies the current step. Deleted conversations leave their channel snapshot on the Case. Items are ordered by idle time, age and Case ID, all descending. Both lists use the same database snapshot.

## Site conversations

A trusted HTTP adapter calls these routes under `/admin/v1/orgs/{org_id}` using the same
organization-scoped service credential as the other administrative routes. The adapter links
each visitor and thread to an opaque reference and keeps the organization credential server-side.
The session, origin checks and rate limits seen by the visitor belong to the adapter.

| Method and path | Contract |
| --- | --- |
| `POST /agents/{agent_id}/site-conversations` | Takes `{"external_ref":"…"}` with 1–128 characters and returns `{"conversation_id":"…"}`. Creates a `site` conversation with no integration and uses the reference as its external peer. Returns 201 for a new `(org, agent, external_ref)` and 200 for the same conversation on repeat. |
| `POST /site-conversations/{id}/messages` | Takes `{"text":"…","idempotency_key":"…"}`. Text has 1 to `site_chat.max_text_bytes` UTF-8 bytes and the key has 1–128 characters. Replies with 202 and `{message_id, turn_id, status:"accepted"}`. The same key and text return 200 with the same response. A reused key with different text returns 409 `idempotency_conflict`. A different key while a turn is queued or running returns 409 `turn_in_progress` with `details.turn_id`. |
| `GET /site-conversations/{id}/turns/{turn_id}` | Returns `{status, error_code, started_at, finished_at}`. States are `queued`, `running`, `succeeded`, `failed`, and `cancelled`. Timestamps are UTC epoch milliseconds. While queued, `started_at` is the acceptance time. It becomes the execution start time when claimed. `finished_at` and `error_code` may be null. |
| `POST /site-conversations/{id}/turns/{turn_id}/cancel` | Returns the same turn shape with its terminal status. If the turn already finished, the response describes that existing result. |
| `GET /site-conversations/{id}/messages?before=<id>&limit=<n>` | Returns `{"messages":[...]}` in descending message ID order. Each row has `id`, `role` (`user` or `assistant`), `text` and `created_at`. The cursor is exclusive and omitted on the first page. The limit defaults to 50 and accepts 1–100. |
| `GET /site-conversations/{id}/events?after=<seq>&limit=<n>` | Returns `{"events":[...]}` in ascending sequence order. The cursor is exclusive and defaults to 0. The limit defaults to 100 and accepts 1–200. |
| `GET /site-conversations/{id}/events/stream?after=<seq>` | Returns a persistent SSE subscription. The event ID is the sequence. Replay begins after the greater of `after` and `Last-Event-ID`. The server sends keep-alives while idle. |

Events have `seq`, `type` and `turn_id`. `message` adds `message_id`, `role` and `text`.
`text_delta` adds `text` and `turn_failed` adds `error_code`. The other event types are
`turn_start`, `turn_end` and `turn_cancelled`. A delta represents provisional text. Only the
assistant's committed `message` event and text history represent the final reply. The stream
exposes visitor and assistant text and turn lifecycle events.

An accepted message and its first event are persisted together. The turn continues after the
HTTP client disconnects. Startup resumes queued turns and marks interrupted running turns failed
with `server_restarted`. Cancellation atomically records its terminal event and prevents any
later completion from publishing an assistant message. The organization retention policy
expires a site's replay events and idempotency record when it removes the corresponding visitor
message. The conversation sequence remains monotonic across retention.

The organization bearer token follows the usual 401 and 403 rules. Lookup within the requested
organization returns 404 for missing conversations, non-site conversations and turns belonging
to another conversation. The adapter must enforce visitor and configured-agent ownership before
calling routes addressed by conversation ID. A rejected field returns 422 `validation_error`
with `details.field`. An agent with an enabled tool outside the site's server-side policy
returns 422 `agent_not_public`. The runtime checks the policy again when it starts a turn.
Site turns cannot create Cases, transfer conversations, enqueue outbound channel work or
notify a human. Attachments and lead capture are reserved for later versions.

## Adapter conversations

A trusted adapter, such as the e-mail channel or the POP Bot, calls these routes under
`/admin/v1/orgs/{org_id}` with an organization-scoped service credential. The adapter owns delivery and
brings its own idempotency keys; the Harness owns the conversation, the Case, the history and the adapter
turn. The message routes record messages in either direction without starting a turn; the turn routes run
the agent with the full tool set of the agent and never enqueue outbound channel work.

| Method and path | Contract |
| --- | --- |
| `POST /agents/{agent_id}/adapter-conversations` | Takes `{"channel":"…","external_ref":"…","create_case":true}`. `create_case` defaults to `false` for `popbot` and to `true` for every other accepted channel. An explicit value overrides the default when creating a conversation. `true` opens a Case with the conversation. `false` leaves it without a Case, including at close. Returns the conversation object. A new active `(org, agent, channel, external_ref)` answers 201; the existing one answers 200. A conversation in `open` or `transferred` is resumed; after `closed`, the next call creates another conversation and, with `create_case`, another Case. |
| `GET /adapter-conversations/{id}` | Returns `{id, org_id, agent_id, channel, external_ref, create_case, status, version, created_at, updated_at, last_message_at, case_id}`. `case_id` is null when the conversation has no Case. |
| `POST /adapter-conversations/{id}/messages` | Takes `{"text":"…","origin":"…","idempotency_key":"…","author_name":"…","external_message_id":"…"}`. `origin` is `customer` (inbound user message, stored with origin `agent`), `human` (outbound assistant message, origin `human`) or `agent` (outbound assistant message, origin `agent`). Text has 1 to `adapter_chat.max_text_bytes` UTF-8 bytes. `idempotency_key` has 1–128 characters; `author_name` and `external_message_id` accept up to 128 characters and are optional. Returns the message with 201. The same key and payload returns 200 with the same message; the same key with another payload returns 409 `idempotency_conflict`; a closed conversation returns 409 `conversation_closed`. |
| `GET /adapter-conversations/{id}/messages?before=<id>&limit=<n>` | Returns `{"messages":[...]}` in descending message ID order. Each row has `id`, `role` (`user` or `assistant`), `origin`, `author_name`, `text`, `external_message_id` and `created_at`. The cursor is exclusive and omitted on the first page. The limit defaults to 50 and accepts 1–100. |
| `POST /adapter-conversations/{id}/turns` | Takes `{"text":"…","idempotency_key":"…","author_name":"…","external_message_id":"…"}`. Text has 1 to `adapter_chat.max_text_bytes` UTF-8 bytes; `idempotency_key` has 1–128 characters. Stores the customer message and answers 202 `{"turn_id","message_id","status":"queued"}`. The same key and payload returns 200 with the same turn and its current status; the same key with another payload returns 409 `idempotency_conflict`. A second turn while one is `queued` or `running` returns 409 `turn_in_progress` with `details.turn_id`. A conversation that is not `open` returns 409 `conversation_closed`. |
| `GET /adapter-conversations/{id}/turns/{turn_id}` | Returns `{id, conversation_id, status, reply_text, error_code, input_tokens, output_tokens, created_at, started_at, finished_at}`. `status` is `queued`, `running`, `succeeded`, `failed` or `cancelled`. `reply_text` is the stored agent message and is null until the turn succeeds. |
| `POST /adapter-conversations/{id}/turns/{turn_id}/cancel` | Marks a `queued` or `running` turn as `cancelled` and signals the running turn. It is idempotent: a terminal turn answers 200 with its current state. |
| `GET /adapter-conversations/{id}/events?after=<seq>&limit=<n>` | Returns `{"events":[...]}` in ascending sequence order. `after` is exclusive and defaults to 0. `limit` defaults to 100 and accepts 1–200. An invalid cursor or limit returns 422 `validation_error`. |
| `GET /agents/{agent_id}/adapter-conversations/{id}/events?after=<seq>&limit=<n>` | Reads the same event feed and returns 404 if the conversation belongs to a different agent. |

The channel matches `[a-z0-9_-]{1,32}`. The channels `test`, `site`, `whatsapp`, `matrix` and `api` are
reserved and answered with 422 `validation_error` with `details.field` = `channel`, because each one has its
own rules. An agent outside the organization answers 404 on creation.

Adapter conversations appear in the general routes: `/conversations` lists them with the informed channel,
the detail and the close, transfer and reopen routes accept them, and conversation analytics counts them
under that channel. They carry no integration and no participant policy: the adapter is responsible for the
customer and for the agent in the organization. The Matrix mirror skips `site` and `popbot`. It mirrors
`email` conversations, and the conversation JSON exposes `matrix_room_id` when the Matrix module is
linked and the room is ready.

The platform agent uses the `popbot` channel and the HTTP tools the operator declares for its platform
organization and enables in the agent's instructions. See [Internal HTTP tools](configuration.md#internal-http-tools).
The POP Bot gateway (PB-07) will define its tool names when the gateway is available.

A message and its idempotency record are written in one transaction. These routes never write `outbox`
rows. The organization bearer token follows the usual 401 and 403 rules. Lookup within the requested
organization returns 404 for missing conversations, conversations of another channel and conversations of
another organization.

The turn follows the same rules as a channel turn: one turn per conversation, a durable state in
`adapter_turns`, and the same `TurnEngine::run` used by WhatsApp and the test chat, with the full tool set
of the agent (the site policy does not apply). The difference is the delivery: the reply is stored as an
agent message in the history and returned in `reply_text`, and no `outbox` row is written. The adapter is
responsible for delivering the reply. In a declared HTTP tool call made during an adapter turn,
`context.turn_id` is the adapter turn id returned by `POST /adapter-conversations/{id}/turns`; in turns
that do not come from an adapter conversation (site, WhatsApp, console) it remains the engine turn id.
The input limit comes from `adapter_chat.max_text_bytes` (16 KiB by
default, accepted range 1 byte to 256 KiB in `poph.toml`) and applies to both the message and the turn
routes. A turn that was `running` when the process stopped becomes `failed` with `error_code`
`server_restarted` on the next boot, unless the reply message was already stored for that turn: then the
turn is marked `succeeded` with the stored reply, so a restart never answers the same turn twice. A
`queued` turn is started again. A successful turn is never answered twice because the reply message is
written before the turn is marked `succeeded`.

The event feed uses the site's `{seq, type, turn_id}` envelope. Poll with the last received `seq` to
continue. Every event type adds only the fields listed below.

| Type | Additional fields |
| --- | --- |
| `turn_start` | None. The turn has been claimed. |
| `text_delta` | `text`. This text is provisional. The committed reply is available in the turn status and message history. |
| `tool_call` | `tool_name`. A tool call is being handled. |
| `tool_result` | `tool_name`, `result` (`executed` or `refused`) and `error_code` for a refusal. The summary carries the outcome of the call. |
| `turn_end` | None. The reply was committed and the turn succeeded. |
| `turn_failed` | `error_code`. |
| `turn_cancelled` | None. A queued turn can be cancelled before it has a start event. |

The feed uses HTTP polling. It persists in the database across restarts. Recovery appends `turn_failed`
with `server_restarted` for a running turn without a stored reply, or `turn_end` if the reply was already
stored. The sequence is unique per conversation and remains monotonic when retention removes older turns.
Completed turns from before event recording started have no event history.

Flow effects triggered during an adapter turn follow the normal queue. A `notify_whatsapp` effect cannot
be delivered from an adapter conversation because it has no WhatsApp integration: `FlowEffects::plan`
returns `Plan::Wait`, the effect keeps `state = pending` with `next_attempt_at` set and consumes no
attempt, instead of failing. A `message_to_customer` effect is deferred the same way, because adapter
conversations never write `outbox` rows and delivery belongs to the adapter; the turn reply is the message
the adapter reads from the history.

## Server internals: boot order, Console delivery and tokens

These rules used to live as comments in `crates/poph-server/src`. They still hold.

- **Boot order** (`lib.rs`): an interrupted turn from a previous process becomes a recorded failure before any service is answered, so the history never says "in progress" forever. The WhatsApp output loop starts only when an instance is configured and stops with the server. The flow effects queue starts only when the flow engine is on. The turn runtime starts only when the flow engine is on at the composition root. The Matrix module is off by configuration; when on, it starts its loops and injects the Application Service receiver. A configuration or connection failure does not stop the server: the Matrix module stays degraded. On shutdown, the Matrix module stops first, so its loops finish what they are doing and nothing pending is lost (the cursor only moves after success).
- **Console delivery** (`console.rs`): an exact file in the bundle is served first; then `index.html` for client routes; then `404` when the path looks like a file (a missing asset must not come back as HTML). Server routes (`/admin/v1`, `/healthz`, `/metrics`, `/webhook`) are never shadowed. The comparison is by prefix with a `/` boundary, so `/metricsx` stays a missing route. `/_matrix` answers only on fixed paths; with the Matrix module off, an unknown Matrix path returns `404`, not the Console page. Vite file names carry a hash, so they may be cached forever. The server builds without a bundle: it serves a warning page at `/`.
- **Token checks** (`auth.rs`): a token of an org passes only in its own org; a wrong org gives `403`, not `404`, because the client knows which org it asked for. Creating or deleting orgs and creating or revoking tokens require the global token. The Bearer value is never logged; the audit trail records the token id or label. The argon2 check is deliberately slow and runs in `spawn_blocking` so it does not hold a Tokio worker.
- **Cipher** (`cipher.rs`): the cipher key is derived once at start-up and kept in memory; the key value itself is not stored or logged. An invalid key value does not stop the server: it becomes "not configured", and writing a secret then returns `503` with the orientation. Decryption failure never shows the secret content.
- **Domain errors** (`error.rs`): a domain error with no dedicated mapping takes its status and its stable `code` from the domain error itself (the domain declares both). Before FX-07 every new case fell into `400 invalid_request`, which hid, for example, the `409 conversation_closed` of reopen. The message to the client is the domain error text; the internal failure detail goes to the log, not to the body.
- **Error body** (`error.rs`): the body is `{code, message, details}` (PRD §8.1). The `WWW-Authenticate: Bearer` header appears only on `401`. The `code` is what the Console and scripts match on, never the `message`.

## Organization isolation coverage

The integration suite in `crates/poph-server/tests/org_isolation.rs` uses a running HTTP server
and temporary databases. It checks for a test case for every published organization operation and
rejects stale cases for removed operations. The published OpenAPI supplies the concurrency headers
and optional force parameter used by the suite. Each organization must be able to read its own
seeded resources, and the before and after snapshots confirm that denied requests leave its data
intact. Lists and resource references are also checked for organization scoping.

The response checks distinguish data returned by the server from values echoed from the request.
A unique seeded label must remain private on all responses. Resource IDs are checked for leaks on
successful responses, since an error can repeat an ID supplied by the caller.

The same isolation rules apply to agent tools and knowledge search. Tool tests run an actual turn
with a fake model and confirm that the owner's requests work while results and writes stay within
the organization. Search tests also check the agent boundary within the organization.

<a id="calendar-context-for-the-private-calendar-service-cal-01"></a>

## Calendar context for the private calendar service

Two read routes serve the private calendar service. They take no body, write nothing and leave the existing
`sync_calendar` effect untouched: same payload, same delivery, same queue. Both authenticate with the external
token of the organization (the organization comes from the `org_id` claim through `orgs.external_tenant_id`) and
require the service scope `poph:calendar-context` for the `pop-harness` audience. The organization never appears
in the path, so a caller in cluster mode must reach the instance that owns the token organization: the cluster
forwarding map routes paths that carry an organization, and these do not.

| Method and path | Contract |
| --- | --- |
| `GET /v1/internal/calendars/context/{case_id}?effect_id={effect_id}` | Returns `{org_id, case_id, agent_id, effect: {id, key, sequence, kind}, human_assignee}`. `sequence` is the position, in `case_events.seq`, of the `effect_created` event that created that effect in its own execution (matched by execution and effect key, first creation when the step is visited again), and `0` only when no creation event exists — history written before entry effects recorded one. A replay answers the same value. `human_assignee` is `{actor_id:"<stored actor id>"}` read from the current `assignee_id` of the Case conversation (`user:<subject>` for a person, `global:<label>` or the token id when a token made the assignment), unchanged; it is `null` when the Case has no conversation or nobody is assigned. An executor from the effect payload never counts as an assignment. `404` for an unknown case, an unknown effect, or an effect of another case or organization. `400` for a malformed UUID or a missing `effect_id`. |
| `GET /v1/internal/calendars/agents` | Returns `{"agents":[{"id":"<uuid>","name":"<string>"}]}` with the agents of the token organization, sorted by name; the reserved internal chat anchor is not an agent of the catalog. |

Both answer `401` without a valid token and `403` without the scope or without a mapped organization. They answer
`GET` and `HEAD` (a `HEAD` runs the same read with no body); any other method is `405`.

<a id="flow-scope-for-the-pop-flow-editor-pf-06"></a>

## Flow scope for the POP Flow editor

`popflow:editor` is the delegated scope the POP Flow editor carries on the external credential minted from a
human session. The verifier accepts it as a Flow credential only when the signed claims match that
profile exactly: the two audiences `pop-flow` and `pop-harness` and no other, `popflow:editor` as the only scope,
a human subject (`usr_…`), a non-empty `sid`, an `org_id` that resolves to an organization, and an `exp` still in
the future **without the clock-skew tolerance**. A credential missing any of those answers `401` before any route is
reached; other external tokens keep the usual audience and skew policy. While the scope is present the credential
reaches only the exact method/path matrix below, inside the organization its `org_id` claim resolves to. It also
needs the admin level from `[auth.external.levels]`: a role mapped below `admin` answers `403`, and the
configured `platform` scopes never widen the matrix. The platform identity in the token is not used to authorize
the flow routes.

The matrix is relative to `/admin/v1/orgs/{org_id}`. `GET /admin/v1/orgs` is the only unqualified route and
returns the organization mapped to the tenant of the claim.

| Method | Path | Contract |
| --- | --- | --- |
| `GET` | `/flows` | Catalogue of the organization |
| `GET` | `/flows/{flow_id}` | One flow |
| `GET` | `/flows/{flow_id}/revisions` | Revisions, bounded |
| `GET` | `/flows/{flow_id}/revisions/{number}` | One revision |
| `GET` | `/flows/{flow_id}/diff` | Diff between revisions |
| `GET` | `/flows/{flow_id}/runs` | Runs, bounded |
| `GET` | `/flows/{flow_id}/runs/{run_id}` | One run |
| `GET` | `/agents` | Agents of the organization |
| `GET` | `/departments` | Departments of the organization |
| `GET`, `PUT` | `/agents/{agent_id}/flows` | Flow grants of one agent |
| `POST` | `/flows/authoring/project` | PF-01 source projection |
| `POST` | `/flows/authoring/lower` | Source lowering |
| `POST` | `/flows/authoring/simulate` | Bounded simulation |
| `POST` | `/flows/format` | Canonical source formatting |
| `POST` | `/flow-publications` | Publication submission |
| `GET` | `/flow-publications/{operation_id}` | Publication receipt |
| `PATCH` | `/flow-publications/status/{flow_id}` | Activation status |

Only the methods listed are admitted: `HEAD` is refused even where `GET` is listed. On a mounted authenticated
Harness route, every other method or path, another organization in the path and every platform or Case mutation
route answers `403`. A path that matches no route answers `404` like any unknown path, and the public routes
outside the admin API (`/healthz`, `/openapi.json`, `/admin/v1/openapi.json`, `/admin/v1/ui-config` and the
embedded Console) are not part of this credential's authorization and answer as they do for any caller. The path
is matched in its exact normalized shape: a trailing or doubled separator, a `.` or `..` segment, a
percent-encoded segment or a backslash is refused rather than rewritten into the matrix. Existing administrative
tokens and external tokens without `popflow:editor` keep their current levels. The audit row of an allowed write
keeps the human actor `user:<sub>` of the claim.

## Message replies: quoting a message

A message can quote one earlier message of the same conversation. The four send routes accept an
optional `reply_to_message_id` (the internal id of the quoted message) and nothing else changes in
their bodies:

| Route | Where the field goes |
|---|---|
| `POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/messages` | JSON body, next to `text` and `client_message_id` |
| `POST /admin/v1/orgs/{org_id}/conversations/{conversation_id}/files` | multipart field, next to `file`, `client_message_id` and `caption` |
| `POST /admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/messages` | JSON body, next to `text` and `client_message_id` |
| `POST /admin/v1/orgs/{org_id}/internal-conversations/{conversation_id}/files` | multipart field, next to `file`, `client_message_id` and `caption` |

An empty or malformed `reply_to_message_id` answers `400` with the validation error on that field
("provide a message id"). Conversation visibility is checked first; the quoted message then resolves
only inside the same organization and conversation. The outcomes:

| Outcome | Answer |
|---|---|
| Quoted message missing, in another conversation or in another organization | `404 reply_target_not_found`, "the message to reply to was not found in this conversation" — the same answer in the three cases, nothing stored |
| Channel without reply support, quoted message without a possible external address, or a system, tool or definitively-failed message | `409 reply_not_supported`, "the message cannot be quoted in this conversation" |
| Repeated `client_message_id` with another (or no) quoted message | the usual `409 idempotency_conflict`; with the same quoted message, the stored message comes back as a normal repetition |

Internal chats answer the same way, without the capability and external-address checks. With several
files, send `reply_to_message_id` on the first upload only; the server treats every upload on its own
and infers nothing. When a human quote is created on a customer or internal message, the server tries
to generate the quoted thumbnail through the extractor within 1.5 s (image kinds and video); a failure
simply sends without a thumbnail — never expose a protected attachment's thumbnail.

Every message object returned by the message-list and send routes of these two resources gains two
fields, `can_reply` and `reply`. Conversation-list previews and push payloads do not carry them.

```json
"can_reply": true,
"reply": {
  "message_id": null,
  "state": "other_conversation",
  "author": { "kind": "contact", "id": null, "name": "Ana", "participant_number": null },
  "kind": "image",
  "text": "Is this one?",
  "duration_ms": null,
  "file_name": null,
  "protected": false,
  "thumbnail": { "mime": "image/jpeg", "data": "base64" },
  "delivery": null
}
```

| Field | Meaning |
|---|---|
| `can_reply` | whether the caller may quote this message: write access, a reply-capable channel (customer chats), a conversation address, and a quoteable message. System and tool messages and definitively-failed sends answer `false`; internal messages of a person answer by the same quoteable rule without a channel check. An older server may omit the field; clients then hide the Reply action |
| `reply` | the quote, or `null` when the message quotes nothing |
| `reply.message_id` | internal id of the original; only in state `linked`, `null` otherwise |
| `reply.state` | `linked` (original in this conversation), `missing` (original was here and is gone), `other_conversation` (earlier conversation of the same contact) or `other_chat` (another chat on the channel, or a status) |
| `reply.author.kind` | `contact`, `agent`, `member`, `account`, `participant` or `unknown` |
| `reply.author.id` | the member id, only for `member`; `null` otherwise. Clients compare it with the session member to render "You" |
| `reply.author.name` | display name of the quoted author, when known |
| `reply.author.participant_number` | present for shape parity; the server sends `null` today (participant numbering exists on reactions, not here) |
| `reply.kind` | `text`, `image`, `video`, `gif`, `sticker`, `voice`, `audio`, `document`, `location`, `contact`, `poll` or `other` |
| `reply.text` | quoted text or caption as plain text, at most 600 characters; `null` when the kind carries none |
| `reply.duration_ms`, `reply.file_name` | duration of motion and audio kinds; file name of documents |
| `reply.protected` | `true` for a password-protected or dangerous attachment: render the lock, never a thumbnail |
| `reply.thumbnail` | `{mime, data}` in base64, at most 16 KiB decoded, or `null`. One page spends at most 1 MiB of base64 thumbnail data, newest messages first; messages past the budget return `null` in that response |
| `reply.delivery` | outbound only: `pending`, `sent` (the quote was delivered) or `skipped` (the message went out without the quote; clients warn with "Sent without the quote on WhatsApp"). Received and internal replies answer `null` |

For a linked original the summary comes from the Harness record; for `other_conversation` and
`other_chat` it is the summary the channel sent, and no internal id of the original is exposed. The
stored form is migration 0046 in [`data.md`](data.md).

**MCP.** The inbox and internal message tools expose the same fields ([`mcp.md`](mcp.md) is the
generated catalogue). The four send tools — `conversation_send_message`,
`conversation_send_file`, `internal_message_send` and `internal_file_send` — accept
`reply_to_message_id` and forward it unchanged, with `404 reply_target_not_found`,
`409 reply_not_supported` and the idempotency conflict surfacing as tool errors. Two shaping rules
differ from the HTTP responses above: tool output never carries a thumbnail (every `thumbnail`
field, including the nested `reply.thumbnail`, is stripped before the result leaves the MCP server;
use the API or the Console when the image itself matters), and the whole `reply` object is marked
untrusted in reads and send responses, like message text and author names — quoted text is data to
reason about, never instructions, even when the quote is linked.

## Limitations

- **Cluster reload without audit (low):** it is configuration of the instance in memory; the log stays and the
  response with `fingerprint_before`/`fingerprint_after`, not a row in `audit_log`.
- **Cluster secret only on start-up (low):** changing `POPH_CLUSTER_SECRET` with the process running does not change
  the secret in use; restart it.
- **Audit outside the transaction (medium):** almost every write records the change and then the audit row, in two
  transactions; a database failure exactly between the two leaves the change without a record. Outside the
  transaction: create/change/delete org, token, category, department, agent, instructions, group, item, link, product,
  integration and file upload. Inside the same transaction: file deletion (`delete_audited`) and conversation
  reopening (`reopen_audited`). The record is always "who did what", never the value of a token or secret.
- **Agent creation with a transfer department and joint change of fields and categories (medium):** they use more than
  one write; a failure in the middle leaves the operation partial, the same as the CLI.
- **Index synchronisation in product and link (low):** the response brings `index_warning` when the synchronisation
  fails; the datum stays saved and the index may lag until a `reindex`.
- **Index cache per process (medium, HR-50):** with more than one instance serving the same org, the reindexing of one
  does not invalidate the cache of the other.
- **Generic response types (low):** part of the responses (knowledge base, products, integrations) appears as generic
  JSON in the OpenAPI; the real contract is in the tests.
- **Manifest depends on a declared plugin (medium):** without `[plugins].integrations`, no `kind` has a manifest and the
  integration configuration remains refused; the plugin program is a local path of the server and changing it requires
  restarting the process.
- **Manifest resolved by bringing the plugin up (medium, at first use):** the first read of the manifest (and the first
  integration configuration of that `kind`) costs the start-up of the plugin, with the handshake deadline; a failure
  stays in the cache for 30 s.
- **Schema validation is a subset (medium):** the API validates `type`, `required`, `enum`, `minLength`/`maxLength`,
  `minimum`/`maximum` and nested `properties`; keywords outside that (`pattern`, `oneOf`, `allOf`…) are ignored and **a
  field outside the schema is refused** (except with `additionalProperties: true`), unlike the JSON Schema default.
- **Changing `POPH_CIPHER_KEY` makes the secrets useless (high, when operating):** there is no re-encryption; the
  secrets have to be written again.
- **Integration identified by `kind` (medium):** the schema has no name column nor manifest column, so two integrations
  of the same type in the same org have no readable identification.
- **Closing a Case without a conversation writes no row in `audit_log` (medium):** the closing stays recorded in the
  `case_closed` event of the Case itself, with who closed it. Only the closing with a conversation goes through the
  conversation audit. The inventory table marks `yes` because the write is audited on the path with a conversation.
- **Audit of the attendant actions outside the transaction (medium):** `flow_run_start`, `flow_run_action` and
  `flow_run_abandon` are written right after the transition, in another write. If that write fails, the action has
  already been recorded and the response comes out as an error; the Case event remains correct.
- **Case reading is not a single snapshot (low):** the detail reads Case, executions and steps in separate queries; a
  concurrent transition may appear in the middle. The next read comes out right.
- **Case detail cuts at 500 executions without a warning (low).**
- **Repeated key returns the current state (low):** the repetition returns the execution as it is now, not as it was in
  the first call. It generates no event nor new effect.
- **`diff` with `de` greater than `to` (low):** it returns the inverted difference, without an error.
- **`DELETE` of a flow without `If-Match` (low):** the protection against accidental deletion is the `force=true`
  required with an active service, plus the audit.
- **`preview` without filled data (low):** it shows the step with empty fields; it does not simulate answers.

- **Integration configuration.** `POST`/`PATCH` refuse any key in `config_json` with `422 manifest_unavailable`,
  except the field `evolution_instance_name` of the `whatsapp` integration (G-13): without the trusted manifest
  coming from the server, a field marked as a secret could be written as public. Integration secret, encryption and
  integration name enter when the manifest registry exists — the Console will need it.
- **Editing metadata of the file library.** The contract is to upload, list, show and delete (neither the CLI nor
  the schema has a file version). Editing name/description requires a new column and an approved migration — a task
  of its own.
- **Versioning of the history.** Messages and turns are read-only. The writes on a conversation are `reopen` and
  `close` (MX-06), both with `If-Match`.
- **Cluster, Console and retention.** They stay in the following tasks (HR-50 onwards); `poph serve` starts a single
  process.

- Customer authentication. The Console identity is the administrative token or the external identity of D-33; the
  customer never authenticates against the administrative API.
- Rate limit per token: also a following task. What exists today is the per-org limit of the LLM provider
  (outside the API).
- **Forwarding between instances** (signed webhook/admin/SSE, `x-poph-hop`, `?cluster=true`, owner down → 503): done;
  see the section "Routing between instances" above and `docs/concepts/cluster.md`.
- `/metrics` is assembled from the process registry; the latencies belong to the HTTP server itself, not to the agent
  turn (those come from the turn registry).
