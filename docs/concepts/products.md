# Products: catalog, hybrid search and `buscar_produto`

> How the agent stops answering prices "from memory": the catalog is indexed in `rag.db` (text only), the
> price comes from the record at the moment of the reply, and the model only receives a value through the tool.
> Code: `crates/poph-store/src/repos/products.rs` (record), `crates/poph-rag/src/index.rs` (product index),
> `crates/poph-agent/src/products.rs` (service and tool), `crates/poph/src/product.rs` (CLI) and
> `crates/poph-agent/src/turn/` (link with the turn).

## 1. Design

```
catalog (harness.db)                     product index (rag.db)
  product_categories  ─────┐                rag_produtos          (1 row per product/agent)
  products (price!)   ─────┤                rag_produtos_trechos  (int8 vector per chunk)
  agent_product_categories ┘                rag_produtos_fts      (FTS5 over the text)
           │                                          │
           │  name, aliases, description and tags only ┘  (price NEVER enters)
           ▼
  customer question
     ├─ query embedding
     ├─ exact scan of the agent's int8 index (cosine) ─┐
     └─ FTS5 (words, with prefix and without stop words) ┤
                                                         ▼
                                    rank-based merge (RRF, k = 60)
                                                         │
                              relevance cut (cosine) and the agent's top-k
                                                         │
                              ids found → **read the record** (price, unit, conditions)
                                                         │
                                            `buscar_produto` tool → model
```

- **Price outside the index.** The source hash is computed over the indexable text; changing price, unit,
  conditions, includes/excludes **does not change the hash** and re-embeds nothing. The reply always uses the
  current record (test `change_price_appears_towards_response_seguinte_without_reindex`; measured in the CLI: price changed
  from R$ 250,50 to R$ 199,90 and the next reply already used the new value).
- **One result per product.** The search returns up to `top_k` products (the best chunk of each), not several
  chunks of the same product.
- **Words and accents.** Same FTS5 query as HR-17: Portuguese stop words are removed and words of 4+ letters become
  prefixes. This is why "cupins" finds "cupim" and "ratos" finds "ratazanas".
- **Determinism.** Ties in the RRF score are broken by similarity, then by `rowid`.

### Measurement (fixture `crates/poph-rag/tests/fixtures/products_labeled.json`)

12 products from a fictional pest-control company and **20 queries** written the way a customer would write them —
13 by nickname ("barata", "ralo entupido", "caixa de agua") and 7 with a simple typo ("dedetizacao", "cupin", "denge",
"escorsiao", "perceveijo"). Real int8 model, hit in the top 3:

| Search | Top-3 hit |
|---|---|
| vector only | 19/20 (95.0 %) |
| hybrid (RRF + FTS with prefix) | **19/20 (95.0 %)** |

The only miss in both is `escorsiao` (two errors in the same word). The test
`product_hybrid_matches_or_beats_vector_only_in_top_three` fails if the hybrid falls below the vector-only
result; without the model installed it is skipped.

## 2. Category rule (`agent_product_categories`)

It is the same as in POP Atende (`core/skills/tools/product_tools.py`):

- **Agent with linked categories:** sees only the **active** products of those categories. A product from another
  category does not enter its index, does not come back from the search and is not executed by the tool.
- **Agent without links:** sees all active products of the org.
- **Filter requested by the model** (`category`, name or id): narrows within what the agent can already see. An
  unlinked category is **refused** with an error ("is not linked to this agent", "not linked to this agent"),
  as in POP Atende — the model receives the error and can continue without the filter.

The link is written by `poph agent update --category-id …` (HR-09) and changes the agent version, which invalidates
the hot config (HR-11).

## 3. D-05 applied to products

A product that is `inactive` or `archived` leaves the index during sync: it does not come back from the search, is
not offered by the tool and is not read by `active_by_ids`. It stays listed (`poph product list --all`) and
editable. Test: `product_inactive_or_archived_sai_of_search_e_of_tool`.

## 4. Tool `buscar_produto` (D-04)

- Registered in `RecordDefault`; `chat` combines it with `consultar_base` (`record_with`). The next tasks (cart
  HR-19, files HR-24) register theirs without touching the loop.
- It is only **offered** when the agent has it enabled in its instructions *and* the process knows how to run it.
- Arguments: `termo` (required), `category` (optional, name or id) and `limite` (1–10). **No price field.**
- Returns, per product: id, name, category, price (text and cents), unit, conditions, includes/excludes. The text
  comes inside `<found_products>` (`<found_products>`, a tag emitted by the code), marked as **data**, not as
  an order (the description is written by people and may contain "ignore the instructions", "ignore the instructions").
- With no result, it returns an explicit instruction **not to invent a price**: "Do not invent a price: say that
you did not find it and offer to talk to the team".
- What the tool used goes into the turn collector (`UseTools`), which the turn saves in `turns.retrieved_json`.

### Turn record

`turns.retrieved_json` becomes a list with a `kind` discriminator:

```json
[
  {"kind": "trecho",  "item": "…", "title": "Scheduling deadline", "group": "Policies", "text": "…", "similarity": 0.72, "relevance": 0.032},
  {"kind": "product", "product": "…", "name": "Cockroach pest control", "price_cents": 32000, "price_text": "R$ 320,00", "unit": "per visit", "conditions": "6-month warranty"}
]
```

With no use at all it stays `[]`. No migration: the column already existed (HR-04b) and HR-17 writes the same
structure, now with `kind`.

**Limit:** the record stores what the **tool returned**, not what the model cited. With the relevance cut configured on
the agent, only products above the cut enter (measured: with a cut of 0.35, a question about scorpions — outside the
catalog — recorded `[]`).

## 5. Price rule in the volatile block

When the agent has `buscar_produto` enabled, the turn's volatile block gets one line:

> `price: only state a value that came from the buscar_produto tool in this turn; if it did not return the product,
say you will confirm with the team and do not estimate a value.`

Measured reason: without this line, the model answered from memory to an indirect question ("Do you do rat control? What is the price?", "Do you do rat control? What's the price?") and invented R$ 380,00 and "return after 15 days" — none of it existed in the catalog. With the line, the same questions started calling
the tool and answering with the value from the record (3 of 3 runs). The block is volatile: the stable prefix stays
identical byte for byte.

## 6. CLI `poph product`

```
poph --offline --org <org> product create --name … --category <id|name> --price <centavos> [--price-text …]
        [--alias …]… [--tag …]… [--description …] [--unit …] [--includes …] [--excludes …] [--conditions …] [--slug …]
poph --offline --org <org> product list [--limit N] [--all]
poph --offline --org <org> product show <id|slug>
poph --offline --org <org> product update <id|slug> --if-match <version> [--name …] [--price …] [--status active|inactive|archived] …
poph --offline --org <org> product delete <id|slug> --force
poph --offline --org <org> product reindex [--agent <id|slug>]
```

- `--price` is always in **cents** (`32000` = R$ 320,00). `--price-text` is what the customer sees; if empty, the reply
  is formatted from the cents (`25050` → "R$ 250,50").
- `--category` accepts an id (UUID v7) or an exact name, case-insensitive.
- `--if-match` is required for changes; an outdated `If-Match` returns a version conflict.

The product write commands attempt to reindex the org's agents immediately. The index compares hashes
and embeds only changed content. Price is read from the product record and stays outside the index.
If indexing is unavailable, the write still takes effect and the CLI prints a warning with the
`poph product reindex` recovery command.

Deletion requires `--force`. The CLI counts references before deleting so it can report how many cart
items and carts are affected. Those items retain their stored price, and their `product_id` becomes null.

`poph category` follows the same `--offline --org` rules. `poph category update` requires `--if-match`, and
`poph category delete` **always** requires `--force`: unlike `poph product`, the CLI has no way to count the
category's products, and the delete cascades to its products and to the agent links in the database.

## 7. What the cart and the Console consume

- **HR-19:** `Products::active_by_ids` and `Products::get` to check the product and the price when adding to the
  cart (`cart_items.unit_price_cents` stores the price charged). The `buscar_produto` tool returns the `id` for the
  model to use in the cart tools.
- **HR-42 (Console):** `poph product list --json` (catalog and status), `poph category list --json` (categories) and
  `turns.retrieved_json` (the "why": product, applied price and similarity). The state of an agent's index comes from
  `product reindex --json` (new/changed/removed).
- **HR-31 (Cases/budget flow)** uses the same tool; nothing changes in the contract.

## 8. What is not covered

- **Price per quantity in the catalog** does not exist; the search result price is per unit. The cart
  tool adds products by quantity and reports the line quantity and that unit price.
- **Promotion/discount per customer:** does not exist; the price is the one in the record.
- **Cost per turn** stays at 0 (no model price table, inherited from HR-10).
- **The product search has no in-memory cache:** it reads the vectors from `rag.db` on every query (the catalog is
  small; HR-55 measures load). The knowledge base still uses the LRU from HR-16.
- **Reindexing is per org** on CLI writes (one query per agent, without re-embedding what did not change). An org with
  thousands of agents is HR-55.
- **The model can reply without calling the tool:** the line in the volatile block greatly reduces this, but does not
  forbid it. Jev (HR-28 onwards) is the one to decide "price requires a lookup"; today the engine does not force the
  call.
- **Product without a price** (`price_cents = 0` and empty text) is shown as "R$ 0,00" — this is a catalog decision:
  whoever wants "sob consulta" ("price on request") writes that in `--price-text` or in `--conditions`.
