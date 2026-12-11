# Runbook 4 — Add a plugin

**When to use:** connecting an integration that runs in an external process (a separate program the server starts
and talks to).

**How it works:** the server starts the program and sends it the first line, the *handshake*, with the protocol, the
org, the type (`kind`), the configuration and the secrets. The program answers with the manifest (name, version,
what it accepts and the configuration format). If the program does not answer, the type shows up as
*unavailable*; the server does not go down. The protocol is described in `docs/reference/plugin-protocol.md`.

**Prerequisites:**

- the plugin program compiled, with an absolute path. To test, the example plugin:
  `cargo build -q -p poph-plugin-eco --bins` (this is what `scripts/plugin-echo.sh` does). The binary goes to
  `target/debug/plugin-eco`.

## Step 1: declare it in `poph.toml`

```toml
[[plugins.integrations]]
kind = "eco"
program = "target/debug/plugin-eco"
arguments = []
```

- `kind` is unique and cannot be empty.
- `program` is a local path on the server. It never comes from a request.
- `arguments` must not carry a secret: they are visible in the process list (`ps`). Secrets arrive only through the
  handshake.

## Step 2: restart the server

The manifest is read on the first query and kept in memory (see "Limits" below). Restart the server ([Runbook 1](start-and-stop.md)).

## Step 3: check

Replace `<id-of-org>` with the org's id (it appears in `poph --config <your poph.toml> --offline org list`, with the
server stopped) and use the admin token in `Authorization`:

```bash
curl -s -H "Authorization: Bearer $TOKEN" http://127.0.0.1:18961/admin/v1/orgs/<id-of-org>/manifests
curl -s -H "Authorization: Bearer $TOKEN" http://127.0.0.1:18961/admin/v1/orgs/<id-of-org>/manifests/eco
```

Output from the verification, with the example plugin and a second type deliberately broken (`/bin/false`):

```json
{"items":[{"kind":"eco","name":"Eco (exemplo)","situation":"ok","version":"0.1.0"},
          {"kind":"quebrado","message":"the plugin of this type did not answer the handshake; check the program declared in `[plugins].integrations`","situation":"unavailable"}]}
```

(The output says: "the plugin of this type did not answer the handshake; check the program declared in `[plugins].integrations`".)

- `situation: ok` = manifest read, with name and version.
- `situation: unavailable` = the program did not answer. For the detail (`.../manifests/quebrado`) the response is `503`
  with `manifest_unavailable`.
- No token: `401`.
- The Operation screen (instance health) shows the same list. **Not verified** in this run, because the Console was not
  opened in the browser.

## Limits

- **Changing a plugin only takes effect after restarting the server.** The manifest stays cached until the process ends.
  The behavior is described in [the plugin protocol](../../reference/plugin-protocol.md#81-the-manifest-on-the-server-hr-44c). I did not repeat the test in this run.
- **A failure stays cached for a while.** A fixed plugin remains unavailable for up to 30 s (figure from the plugin
  list delivery; not re-measured here).
- **Removing a plugin:** delete the block and restart. **Not verified.**

## If it fails

- The server log shows `could not read the plugin manifest kind=... program=... error=handshake refused`
  ("could not read the plugin manifest ... handshake refused"). The cause is usually one of: the program path does not
  exist, the file is not executable, or the program closes before answering.
- Different protocol: the server refuses an incompatible version (`docs/reference/plugin-protocol.md`).

## What not to do

- Do not put a secret in `arguments`.
- Do not point to a program that comes from outside (from a request, from a file sent by a customer).
  The path comes only from the configuration.
- Do not count on swapping a plugin without restarting.
