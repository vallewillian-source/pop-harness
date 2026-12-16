# Console UI modules

> Configuration: [`docs/reference/configuration.md`](../reference/configuration.md#console-customization-ui).
> Code: `console/src/extensions/modules/` (the host runtime) and `console/src/extensions/registry.tsx`
> (the shell registration).

A UI module is an external bundle that the Console mounts inside its own shell, next to the built-in
screens. The Harness owns only the host: the route, the rail item, discovery, the credential guard and
the failure states. The bundle, its API and its assets belong to the module's own service, served from
the same origin as the Console.

## 1. Configure the module

Declare each module under `[[ui.modules]]` in `poph.toml`. The keys and the startup validation are in
the configuration reference; the shape is:

```toml
[[ui.modules]]
id = "example-module"
route = "example"
icon = "grid"
assets = "/_example-module/"
api = "/v1/example-module/"
credential = "session"
section = "management"

[ui.modules.label]
"en-US" = "Example"
"pt-BR" = "Exemplo"
```

- `route` is one segment under `/orgs/:orgId/`; the Console serves the module host screen at
  `/orgs/:orgId/<route>` and below it.
- `label` is the rail and page title per locale; `en-US` is required. The label is product text from
  the configuration, rendered verbatim like the other `[ui]` strings.
- `icon` is a SofaUI icon name in kebab case without the `Icon` prefix, such as `grid` or `bar-chart`.
- `assets` is the `/_<slug>/` prefix the bundle is served from; `api` is the `/v1/<slug>/` prefix its
  HTTP API is served from. Both prefixes must be routed to the module service by whatever sits in
  front of the Console.
- `credential = "session"` is the only accepted value: host requests carry the Console session bearer,
  and the module itself never receives it.
- `section` is optional: `section = "management"` places the rail item in the Management group, after
  the built-in management items. Omitted, the item keeps the default placement after the built-in
  items of the first rail group. Any other value fails configuration validation at startup.

With no module configured, the rail and the routes are exactly as before: no discovery request runs
and no extra route exists.

## 2. Serve the manifest and the capabilities

Discovery runs only in account login mode, for a session that is a member of the organization in the
route. For each configured module the Console first reads the manifest, then asks the module API
whether the module is enabled for that organization:

- `GET <assets>manifest.json` answers `{ "abi": 1, "entry": "<assets>assets/<file>.js", "build_id": "..." }`.
  The entry must be a same-origin `.js` file under `<assets>assets/`; anything else is refused at
  mount time. The manifest is fetched uncached with a bounded timeout.
- `GET <api>capabilities` with the session bearer answers
  `{ "status": "enabled", "abi": 1, "org_id": "<organization id>", "features": ["..."] }`.
  `org_id` must equal the organization in the route. When it does not, the Console refreshes the
  session bearer for the tab once and probes again; a persistent mismatch is a denied module.
  Other statuses (`disabled`, `denied`, `unavailable`) keep the module out of the rail.

The bundle is imported only when the module route is rendered, never for the rail item alone.

## 3. The mount contract (ABI v1)

The bundle default-exports (or names) a `mount` function:

```ts
export function mount(element, host) {
    // render into `element`, read host.path / host.search for the below-route URL
    return {
        update(nextHost) { /* host changed: locale, theme, path or search */ },
        unmount() { /* release listeners, timers and subscriptions */ },
    };
}
```

The host object carries:

| Field | Meaning |
|---|---|
| `orgId` | the organization id from the route |
| `locale` | `pt-BR` or `en-US` |
| `theme` | `light` or `dark` |
| `path` / `search` | the URL below the module route (`/` at the base) |
| `navigate(to)` | navigate below the module route; targets outside it are refused |
| `request(request)` | call the module API through the guard in section 4 |
| `openCase(caseId)` | open the conversation of a case; see section 4 |

`update` is called with a fresh host whenever the route, locale or theme changes, so the module does
not need to reload to follow the Console.

## 4. Requests and `openCase`

`host.request({ method, path, body?, ifMatch?, idempotencyKey?, timeoutMs? })` resolves to
`{ status, body, etag? }`. The guard enforces, before anything is sent:

- `path` is same-origin and below the configured `<api>` prefix, with no traversal segments;
- `method` is one of `GET`, `POST`, `PUT`, `PATCH`, `DELETE`;
- the only allowed headers are `If-Match` and `Idempotency-Key` (the `ifMatch` and `idempotencyKey`
  fields, or the same names in `headers`);
- the timeout is bounded (10 s by default, at most 30 s).

A `401` answer triggers one session refresh and one retry; the refreshed credential goes through the
same module. Guard violations reject with a typed `ModuleError` (`path_denied`, `method_denied`,
`header_denied`, `invalid_timeout`) and send nothing.

`host.openCase(caseId)` reads the case through the admin API
(`GET /admin/v1/orgs/{org}/cases/{case}`) and navigates to its conversation at
`/orgs/:org/inbox/<conversationId>`. Failures reject with a typed `ModuleError` and never navigate:
`invalid_case_id` for an empty id, `case_not_found` when the case does not exist in the organization,
`case_without_conversation` when the case has no linked conversation, and `case_unavailable` for
other HTTP or network failures (the HTTP status rides along when there is one).

## 5. What the person sees

- **Rail item.** A module appears in the rail only while discovery is
  `ready`: manifest and capabilities agree, the ABI matches and the capability status is `enabled`
  for the route organization. By default it sits after the built-in items; with
  `section = "management"` it sits in the Management group instead. The item follows the rail's
  active state on the module route, its collapsed form (icon with the localized tooltip) and the
  mobile navigation, like every other item.
- **Direct URL.** Opening `/orgs/:orgId/<route>` without a ready module shows a contained state
  inside the shell instead of a blank screen or a redirect: loading while discovery runs,
  unavailable when the manifest or service cannot be reached, denied when the capability belongs to
  another organization, disabled when modules are not enabled for the session, and a mount error
  when the bundle cannot be loaded or mounted. The unavailable, denied and mount-error states offer
  a retry that re-runs discovery or the mount.
- **Nothing configured.** With an empty `modules` list the Console performs no module request and
  renders the rail and routes exactly as it does for a build without this feature.

## 6. Limits

- One credential mode: `session`. A module that needs a scoped exchange of its own is out of scope
  for this host.
- The module is same-origin only: the host refuses foreign origins, absolute URLs and traversal
  paths in manifests, entries, navigation targets and requests.
- The bearer reaches the module service only through `host.request` and the capabilities probe. It
  is never exposed to the bundle as a value, and responses are returned without it.
- One module per `route`, `id`, `assets` prefix and `api` prefix; overlaps fail configuration
  validation at startup, and the Console drops an invalid entry with a warning if it still arrives.
