# Runbook 6 — Cluster and forwarding between instances

**When to use:** when there is more than one POP Harness instance, each with some organizations. Also when an org was
served by the wrong instance, when the map of who lives where needs to change, or when a request comes back with `421`
or `503`.

**How it works:** all instances read the same map file (`cluster.toml`), and each organization has a single owner. If a
request arrives at an instance that is not the owner, that instance forwards it to the owner, signed, and the owner
answers as if it had received it directly. The file format, the rules and the list of error codes are in
`docs/concepts/cluster.md` and `docs/reference/api.md`. Only the operation is covered here.

**Prerequisites:**

- a `cluster.toml` on each instance, with the same content, except for each one's `instance_id`. It sits next to
  `poph.toml` (or at the path given in `POPH_CLUSTER`);
- the cluster secret (`POPH_CLUSTER_SECRET`) set in the environment of **all** instances, with the same value, before
  starting. It never goes in the file;
- the same global token on all instances (`[admin] global_tokens`), so that reloading and the consolidated list work
  on any of them;
- the instances can reach each other through the URLs in the map.

## Step 1: check the map before starting

```bash
export POPH_CLUSTER_SECRET='<cluster secret, kept outside the repository>'
BIN=target/debug/poph
$BIN --config <poph.toml-desta-instance> cluster check
$BIN --config <poph.toml-desta-instance> cluster show
```

Replace `<poph.toml-desta-instance>` with the absolute path of the `poph.toml` of the instance you are on.
The addresses `127.0.0.1:18901` and `:18902` in the examples are the ones used in this section's verification; use
your installation's.

Real output of `cluster check` with a valid map:

```text
Valid cluster map: /tmp/hr58b2-run-2/a/cluster.toml
  2 instance(s)
  fingerprint: a222897d055e72f43f624231b84a35c9
  segredo compartilhado: definido (POPH_CLUSTER_SECRET)
```

(Program output: "valid cluster map", "2 instance(s)", "shared secret: set (POPH_CLUSTER_SECRET)".)

What to check in `cluster show`: the "local instance" is this machine, and each org appears on the line of the instance
that should own it. Without `cluster.toml`, `show` says `mode: single instance`, which is
expected on an installation without a cluster.

Each instance shows two fingerprints. The "fingerprint" includes the local instance, so it differs on each one; to
compare the map between instances, use the "map fingerprint (without the local instance)", or `cluster check --remote`
from step 3. This is the same fingerprint that appears in `/healthz` as `cluster_map_fingerprint`.

If `check` rejects it, it lists each problem by key in the file. Real example: `orgs.<id>: instance "c" does not exist in
instances` ("instance 'c' does not exist in instances"). Fix it and run again; it exits with code 1 while there is a problem.

## Step 2: change the map without restarting

1. Edit the instance's `cluster.toml`.
2. Reload that instance (global token; an org token does not work):

```bash
curl -s -X POST -H "Authorization: Bearer <token-global>" http://127.0.0.1:18901/admin/v1/cluster/reload
```

3. Do the same on the other instance.

The response includes `changed` (changed), `fingerprint_before` (before), `fingerprint_after` (after), `orgs_that_swapped`
(orgs that switched) and the instances added or removed. While the two instances do not have the same map, a request
between them is refused with `421 map_divergent` (divergent map); no request is processed with the wrong map.

**Reloading does not move data.** If an org goes from instance `b` to `a`, the data stays on `b` until you export and
import it ([Runbook 3](backup-and-restore.md)). Until then, the new owner does not have the data, and the org appears empty or missing to whoever
calls. This specific case was not tested.

**Bad cases, shown in this verification:**

- **File with a typo:** the reload responds `400` with `invalid_cluster` and the list of problems. The map in use stays
  the previous one. Check with `curl -s http://127.0.0.1:18901/healthz`: the `cluster_map_fingerprint` field does not
  change. Fix the file and reload.
- **File deleted** (or `POPH_CLUSTER` pointing to a wrong path): the reload responds `200` with `mode: single_instance` in the `after` summary (single instance), and the instance starts treating **all** organizations as its own.
  This is dangerous, because it may answer for an org that belongs to another instance. Restore the file and reload; the
  mode goes back to `cluster` and the map fingerprint is the same as before.

## Step 3: check the instances against each other

```bash
$BIN --config <poph.toml-desta-instance> cluster check --remote
```

The command queries the `/healthz` of each other instance (3 s timeout each, in parallel). With both online and the
same map, the output is this, and the exit code is 0:

```text
consulta remota (mapa location: 9a6b810b853d4649e51e27f2c5056959):
  b (http://127.0.0.1:18902): ok (mapa 9a6b810b853d4649e51e27f2c5056959)
  all instances answer with the same map
```

(Program output: "remote query (local map: ...)"; "all instances answer with the same map".)

The three possible problems, with exit code 1:

- **unreachable**: the other instance did not answer (down, wrong port or URL). Shown with `b` stopped:
  `unreachable — error sending request for url (…/healthz)`.
- **`divergent map — it uses <fingerprint>`** (divergent map — it uses <fingerprint>): the other one's map is different.
  Shown by editing and reloading only `a`.
- **`divergent identity`** (divergent identity): the other one declares itself with a different `instance_id`.
  Not verified in this run.

Without `--remote`, the command only validates the local file. With `--json`, the result comes in a format for scripts.
The command does not check the URL of the instance itself.

## Step 4: see the organizations of all instances

```bash
curl -s -H "Authorization: Bearer <token-global>" "http://127.0.0.1:18901/admin/v1/orgs?cluster=true"
```

Each organization includes `instance`, and the `instances` field includes `situation` per instance: `location`, `ok` or
`unreachable`. When an instance is down, it shows as `unreachable` with `orgs: 0` and a `message`, and the list returns
`200` with the organizations from the others. Each neighboring instance has a 2 s timeout. Without the parameter, the
response shows only this instance's organizations. With an org token, the parameter is ignored.

Shown with `b` stopped: the list came back with `200` in about 0.4 s, with `b` marked as `unreachable`.

## Step 5: diagnose a forwarding error

| Response | What it means | What to do |
|---|---|---|
| `421 map_divergent` | the map of the instance that forwarded is different from this instance's map. `details` includes `fingerprint_local` and `fingerprint_received` | run `cluster check --remote` on the instance that answered; align the `cluster.toml` of both and reload both |
| `421 forwarding_loop` with `details.owner_instance` | the organization does not live on this instance, and the request had already been forwarded | this instance's map is wrong: check `cluster show` here and fix the file |
| `421 forwarding_loop` with `details.hop` | a request that was already forwarded arrived asking for one more forward | sign of a mismatched map; do as above |
| `503 instance_outside` | the owner did not answer (connection refused or timeout). `details` includes `instance` and `url` | bring the owner up ([Runbook 1](start-and-stop.md)) and check its `/healthz`. There is no automatic retry: the caller has to repeat the request |
| `401 invalid_signature` | signature does not match, timestamp outside the 60 s window, instance not declared in the map, or repeated nonce | check that `POPH_CLUSTER_SECRET` is the same on both and restart if it changed; check that the clocks of both machines are right |

Shown in this verification: `421 map_divergent`, `421 forwarding_loop` (with `owner_instance` and with `hop`), `401` for
an old timestamp, for a tampered signature and for an unknown instance, `503 instance_outside`. A difference in secret
between instances was **not** tested.

**Procedure: an organization was served by the wrong instance**

1. On the instance that answered, run `cluster show`: does the organization appear on the line of the instance that should
   own it?
2. Run `cluster check --remote`: does the other instance have the same map?
3. If not, fix the `cluster.toml` of the wrong instance, reload that instance, and then the other.
4. If the response was `503`, bring the owner instance up.
5. Check from the instance that answered: the organization should come back the same as from the owner.

## What does NOT exist yet

- Moving an organization between instances automatically. Today it is export and import by hand ([Runbook 3](backup-and-restore.md)).
- Automatic retry or switching instance when the owner fails in the middle of a request.
- The Console screen using `?cluster=true`. The operation screen does not show the instances yet.
- Forwarding with the global token. The original `Authorization` travels along, and the owner is the one who validates it.

## What not to do

- Do not edit one instance's map and expect the others to follow. Reload both.
- Do not delete `cluster.toml` to "undo" a change. The instance becomes a single instance and starts answering for all
  organizations.
- Do not change `POPH_CLUSTER_SECRET` with the server running. The change only applies after restarting, and until then
  the instances do not sign or verify with the same secret.
- Do not move an organization between instances without moving its data first.
- Do not put the secret in `cluster.toml`, in `poph.toml`, in a log or in a message.

## Not verified in this run

- Instances on different machines and with HTTPS: the verification used two HTTP ports on the same machine.
- `divergent identity` in `cluster check --remote`.
- Reload with an org token (should return `403`): not tested in this run. The `401` without a token was tested.
- Different secret between instances, and a clock outside the 60 s window: not tested.
- Forwarded live chat (SSE): covered by the automated test of HR-50b-2, not repeated here.
- Real WhatsApp messages arriving at the wrong instance: not verified, because there is no Evolution in this run.
- Moving an organization with data between instances: not tested.
