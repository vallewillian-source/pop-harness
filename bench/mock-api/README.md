# Mock business API for the benchmark

A local HTTP service with a fixed business domain: policies, orders, delivery slots and
departments. It exists so that every harness under measurement calls the same tool schemas
and receives the same answers.

The service is deterministic. No response depends on a random seed, on the clock or on
previous calls: the data comes from `data.json`, the reference date for policy decisions is
`2026-12-05` (stored in the same file), and every generated identifier is a hash of its
inputs. A new process answers exactly like the previous one.

## Run

```bash
python3 bench/mock-api/server.py
```

It listens on `http://127.0.0.1:18777` (loopback only) and logs one line per request to
stderr. `--host` and `--port` exist for local experiments; the reserved port is `18777`.

Only the Python 3 standard library is used. There is nothing to install.

## Endpoints

| Method | Path | Purpose |
|---|---|---|
| `GET` | `/health` | Liveness. Returns `{"status": "ok", "service": "mock-api"}`. |
| `GET` | `/tools` | The six tool schemas, identical to `tools.json`. |
| `POST` | `/tools/<name>` | Calls one tool. The body is the argument object. |

The tool result is the response body, `200`. Errors use
`{"error": {"code": "...", "message": "..."}}` with `400` for a bad request, `404` for an
unknown tool, order, slot or date, `405` for a wrong method and `413` for a body over
64 KiB. Arguments are validated against `tools.json`: a missing, unknown or non-string
argument is a `400`.

Example:

```bash
curl -s -X POST http://127.0.0.1:18777/tools/get_order \
  -H 'Content-Type: application/json' -d '{"order_id":"4821"}'
```

```json
{"order_id": "4821", "status": "delivered", "items": [{"sku": "SKU-1001", "name": "Wireless keyboard", "quantity": 1, "unit_price": 149.9}, {"sku": "SKU-1002", "name": "USB-C cable", "quantity": 2, "unit_price": 29.9}], "total": 209.7, "delivered_at": "2026-11-28"}
```

## Tools

The schemas are in `tools.json`, in the OpenAI function format. `tools.json` is the single
source of truth for the argument names: the server reads it and accepts exactly the
properties listed there.

| Tool | Arguments | Response |
|---|---|---|
| `search_knowledge` | `query` | `answer`, `sources` |
| `get_order` | `order_id` | `order_id`, `status`, `items`, `total`, `delivered_at` |
| `start_exchange` | `order_id`, `reason` | `exchange_id`, `status` |
| `list_slots` | `date` | `slots` (`slot_id`, `time`) |
| `book_slot` | `slot_id`, `customer_id` | `booking_id`, `slot_id`, `time` |
| `transfer_to_department` | `department`, `reason` | `transfer_id`, `department` |

Behaviour of each tool:

- `search_knowledge` scores the fixed knowledge base by keyword overlap and returns the
  best entry; when nothing matches it returns a generic answer with an empty `sources`
  list. The answers carry the policy facts: exchange within 7 days, 90-day warranty,
  delivery in 3 to 5 business days, support monday to friday from 09:00 to 18:00.
- `get_order` returns one of the five orders and a `total` computed from the items.
- `start_exchange` applies the policy against the reference date: an order that is not
  delivered, or was delivered more than 7 days before the reference date, gets
  `{"exchange_id": null, "status": "rejected"}`. An accepted request gets
  `status: "accepted"` and an identifier derived from the order and the reason.
- `list_slots` returns the four times (09:00, 11:00, 14:00, 16:00) of one schedule date
  from 2026-12-07 to 2026-12-11, with `slot_id` in the form `YYYY-MM-DDTHH:MM`.
- `book_slot` returns a booking derived from the `slot_id` alone, so a slot has at most one
  reservation: repeating the call, with the same customer or another one, returns the same
  `booking_id` and never creates a second reservation.
- `transfer_to_department` accepts the four departments comercial, suporte, financeiro and
  logistica, and derives the `transfer_id` from the department and the reason.

## Domain data

`data.json` holds the whole domain: the policy numbers, the five orders, the schedule and
the knowledge base. Status values are `delivered`, `in_transit`, `cancelled` and `packing`.

| Order | Status | Delivered at | Items |
|---|---|---|---|
| `4821` | `delivered` | `2026-11-28` | 2 |
| `4822` | `in_transit` | — | 1 |
| `4823` | `cancelled` | — | 1 |
| `4824` | `delivered` | `2026-11-23` (12 days before the reference date) | 1 |
| `4825` | `packing` | — | 2 |

## Tests

```bash
python3 -m unittest discover -s bench/mock-api -v
```

`test_contract.py` checks the health response, that `tools.json` matches what the server
accepts, and the shape and content of every tool response, including the fixed domain and
the error paths. `test_idempotency.py` checks that repeated calls return the same result,
that booking the same slot never produces a second booking, and that a fresh server process
answers exactly like the first one.

The tests start the same server class on an ephemeral port, so they never touch `18777` and
can run while the service is up.
