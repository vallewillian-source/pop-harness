# English names: the canonical dictionary and the rename plan

This document is the policy behind `scripts/english-names.tsv`, the single source of truth of the
English-only mission. The TSV says, for every Portuguese name in the repository, which English name
replaces it and which part of the mission applies the change. The document says what the columns mean,
how a name was decided, which wave consumes which class, and what the checker refuses.

The dictionary is kept in three files:

| File | Role |
|---|---|
| `scripts/english-names.tsv` | The map: one row per source, `source<TAB>target<TAB>class<TAB>where`. |
| `scripts/english-names.py` | The loader: `--validate`, `--lookup`, `--classes`. |
| `docs/contributing/english-names.md` | This policy. |

The map **does not rename anything**. It records decisions; the waves apply them. A row is added or
changed in the same change that applies the rename it records, and `python3 scripts/english-names.py
--validate` must pass with the change. `scripts/glossary-map.txt` (the Portuguese term dictionary) and
`scripts/allow-names.txt` (the published-name allowlist) are inputs, as is `console/src/i18n/pt-BR/`.

## Status

As of this dictionary: 2,514 rows, 1,049 of them renaming and 1,465 keeping the name, across the 18 classes
below. `python3 scripts/english-names.py --validate` exits 0 with 0 unresolved sources. EN-25 added the 291
rows of the names that became English in the residual rename, and EN-23 added the rows that keep the values
that come from outside (the Jev wire values and format, the tool names, the Matrix event types, the stored
codes and the frozen test fixtures), so every name the tree carries has a row.

## The four columns

- **source** — the name as it exists today, written the way the tree writes it: a table has no quotes, a
  route keeps its leading `/` and its `{org_id}`, a flag keeps its dashes, a command keeps its spaces,
  a path is repository-relative. It is the string a wave searches for.
- **target** — the English name. When it equals the source the mission keeps that name: it is already
  English, or it is a language builtin that no one may rename. A row never means "keep both names".
- **class** — one of the 18 classes below. It decides the shape of the target and the wave that applies
  the row.
- **where** — where the name occurs (`table`, `column`, `route`, `IR key`, `tracing key`, `file path`,
  `frozen example`, `binary`, `word of a published name`…), taken from the published inventory, the
  allowlist and the tree. It also carries the justification when two renamed sources land on one English
  name (`; same English name as …`) and the reason a fragment exists at all (`word of a published
  name`: a segment the allowlist keeps, such as `endereco` inside `--endereco`).

## Classes

The shape column is the rule `--validate` enforces with a regular expression; `snake_case` means
`^[a-z][a-z0-9_]*$`. Rows and renames are the counts in this dictionary.

| Class | What it names | Shape | Rows | Renamed | Wave |
|---|---|---|---|---|---|
| `term` | A word, or a word of a published name the allowlist keeps whole | `[A-Za-z_$][A-Za-z0-9_$]*` | 338 | 58 | 1 |
| `identifier` | An OpenAPI schema object, including the generated `ListJson_*` components | `[A-Za-z_$][A-Za-z0-9_$]*` | 106 | 44 | 1 |
| `tracing_key` | A `tracing::…!(key = …)` field | `snake_case` | 76 | 5 | 1 |
| `table` | A SQLite table | `snake_case` | 55 | 12 | 2 |
| `column` | A SQLite column | `snake_case` | 198 | 41 | 2 |
| `index` | A SQLite index (`ix_`/`ux_`) | `snake_case` | 110 | 28 | 2 |
| `trigger` | A SQLite trigger | `snake_case` | 7 | 2 | 2 |
| `route` | An HTTP route, with `{placeholders}` | `^/…$` | 92 | 7 | 3 |
| `operation_id` | An OpenAPI `operationId` | `snake_case` | 213 | 86 | 3 |
| `json_field` | A JSON field of the HTTP API, of the plugin protocol or of the backup format | `snake_case` | 240 | 139 | 3 |
| `error_code` | A published error code | `snake_case` | 39 | 39 | 3 |
| `cli_command` | A clap command path, and a binary shipped by the project | `kebab-case`, words separated by one space | 127 | 18 | 4 |
| `cli_flag` | A clap long or short flag | `--kebab-case` | 89 | 17 | 4 |
| `env_var` | A `POPH_*` variable read from the environment | `UPPER_SNAKE` | 77 | 28 | 4 |
| `config_key` | A `poph.toml` key, dotted | `snake_case` with `.` between sections | 112 | 47 | 4 |
| `metric` | A `poph_*` metric name | `snake_case` | 71 | 34 | 4 |
| `flow_keyword` | A word of the flow language, a keyword argument of a declaration, or an IR key | `[A-Za-z_][A-Za-z0-9_]*` | 199 | 104 | 5 |
| `file_path` | A repository file whose path carries Portuguese | repository-relative path | 361 | 339 | 6 |

The two binary names (`poph-extractor`, `plugin-fixture`) are `cli_command` rows, because a wave changes
them the way it changes the command path.

## Rules that produced the names

1. **The English already established wins.** `scripts/glossary-map.txt` is the term dictionary and every
   term it maps is used as it stands: `ficha`→`case`, `fichas`→`cases`, `fluxo`→`flow`,
   `fluxos`→`flows`. A wave never invents a second English word for a Portuguese one.
2. **Singular and plural stay consistent** (`ficha`/`fichas`, `fluxo`/`fluxos`, `tabela`/`tabelas`).
   A plural in Portuguese gets the plural in English, not a singular.
3. **Term-by-term, order preserved.** A compound name is translated term by term and keeps the order of
   the source: `poph_conversas_ativas` → `poph_conversations_active`, `estado` → `state`. Where the
   order would read as broken English the row reverses it and says so in `where`:
   `CorpoTransferencia`→`TransferBody`, `itens_de_carrinho`→`cart_items`, `external_id`→`external_id`,
   `max_tokens_saida`→`max_output_tokens`.
4. **Connective words are rendered, not dropped.** `de`/`da`/`dos`/`das`→`of`, `para`/`ao`→`to`,
   `por`→`by`, `com`→`with`, `em`→`in`; `por` becomes `per` where the sense is a rate
   (`max_flows_per_org`, `rate_per_org_per_minute`). A Portuguese `_em` on a timestamp column becomes
   `_at` (`aberta_em`→`opened_at`), never `_in`.
5. **One-way.** A row is a replacement, not an alias: no dual name, no compatibility column, no
   transitional field. A wave renames the source and deletes it. Nothing in the map is applied twice.
6. **Nothing Portuguese in the target.** `--validate` splits every target into words and refuses a word
   the term dictionary knows as Portuguese, except the few words spelled the same in both languages that
   `scripts/allow-names.txt` lists as `term` (`data`, `status`, `total`, `final`, `media`, `resolve`,
   `whatsapp`, `a`, `e`, `o`, `os`, `as`, `no`, `em`, `um`, `ou`, `ja`).
7. **Rows exist for the whole published surface**, not only where a rename happens: every table,
   column, index, trigger, route, `operationId`, JSON field, schema object, command, flag, `POPH_*`
   variable, `poph_*` metric, flow word and IR key, every allowlisted name and every Portuguese path has
   a row, so a wave can look up any name it meets and learn what to do with it. The 823 unchanged rows
   are that answer.

## The Starlark constraint on flow words

A flow word becomes the identifier a script author types, so a target of class `flow_keyword` must be a
valid Starlark identifier **and must not be a reserved word**. `and`, `or`, `not`, `if`, `for`, `in`,
`is`, `class`, `def`, `return`, `lambda`, `True`, `False`, `None`, `while`, `import`, `from`, `pass`,
`break`, `continue` are refused, and so are the rest of Python's keywords (`else`, `elif`, `try`,
`except`, `finally`, `with`, `as`, `assert`, `del`, `global`, `nonlocal`, `raise`, `yield`, `await`,
`async`), because Starlark keeps them.

The combinators are the case that forces a choice:

| Source | Target | Why |
|---|---|---|
| `e` | `all_of` | `and` is reserved. |
| `ou` | `any_of` | `or` is reserved. |
| `nao` | `not_` | `not` is reserved; the trailing underscore keeps it an identifier. |

`all_of`/`any_of`/`not_` also read better than a bare `and` inside `decisao(se = …)`, where the
combinator is a value and not an operator. The other words that Starlark would swallow got the same
treatment:

| Source | Target | Why |
|---|---|---|
| `se` | `condition` | `if` is reserved; `se` is the keyword argument of `decisao(...)`. |
| `entao` | `then` | `then` is free and is what the IR means. |
| `senao` | `otherwise` | `else` is reserved. |
| `contem` | `contains` | `in` is reserved and would be the literal translation. |
| `nenhum` | `none` | Lower-case `none` is free; `None` stays the language constant. |

The language builtins (`True`, `False`, `None`, `abs`, `all`, `any`, `bool`, `dict`, `enumerate`,
`float`, `int`, `len`, `list`, `max`, `min`, `range`, `reversed`, `sorted`, `str`, `tuple`, `zip`) have
a row with target equal to the source. They are not renamed, and `--validate` skips the reserved-word
test for a row that does not change the name.

## Collisions

Two sources may share one English name. `--validate` prints every such group and treats it as legal,
because the point of the mission is that the Portuguese names converge on the English ones.

- **One renamed source onto an English name that already exists** is the normal case: `agente`→`agent`
  while `agent` stays `agent`, and `produtos`→`products` joins the `products` the schema already has. The
  rows carry `same English name as …`, and no justification is needed: it is the same concept.
- **Two renamed sources onto one name** is allowed only where `where` justifies it. Today there is one:
  `formatar` (`poph flow formatar`) and `formato` (`log.formato`) both become `format`, the verb and the
  noun. Two different words would be wrong, because the verb and the noun are one concept, and the two
  live in different surfaces (a CLI command and a configuration key), so neither shadows the other.

The dictionary was checked against the schema, the OpenAPI document, the CLI contract and `poph.toml`:
no table ends with two columns of the same name, no schema object with two properties of the same name,
no two routes and no two sibling keys collide.

## Which wave applies each class

The waves exist so that a rename lands with the test and the migration that prove it. The dictionary is
the same for all of them; what changes is the tool that applies a row.

1. **Module waves (code).** Classes `identifier`, `term`, `tracing_key`. Applied with
   `scripts/rename.sh --map`, which asks `rust-analyzer` and the TypeScript language service for a
   workspace edit, so strings, comments, serialized keys, routes, flags and table names are never
   touched. A module wave ends with `bash scripts/check-names.sh --update-pending`.
2. **Database wave.** Classes `table`, `column`, `index`, `trigger`. Applied by a **new** migration under
   `crates/poph-store/migrations/harness/` (`ALTER TABLE … RENAME TO`, `ALTER TABLE … RENAME COLUMN`,
   drop and create the index or trigger). The English rename is the one exception recorded in
   `AGENTS.md`: the early migration files moved to the English names, and `0026_english_columns` upgrades
   a database created by an older version. The proof is the schema of a database migrated from scratch
   and of an old one, both with the new names.
3. **HTTP contract wave.** Classes `route`, `operation_id`, `json_field`, `error_code`. Applied in the
   server handlers, DTOs and error enum; then `poph openapi` regenerates
   `tests/contracts/base/openapi/openapi.json`, `bash console/gen-api.sh` regenerates
   `console/src/api/schema.d.ts`, and the Console screens and their tests follow. The API client is never
   edited by hand.
4. **Operator surface wave.** Classes `cli_command`, `cli_flag`, `env_var`, `config_key`, `metric`.
   Applied in the clap definitions, in the environment reads, in the `poph.toml` deserialization and in the
   metric registration.
   `tests/contracts/base/cli/` is regenerated by the CLI contract test.
5. **Flow language wave.** Class `flow_keyword`. Applied in `crates/poph-flows` (`language.rs` for the
   registered words, `form.rs` for the keyword arguments, `ir.rs` and `diff.rs` for the serialized keys)
   and in the frozen IR baselines under `tests/contracts/base/flows/`. Stored execution JSON is migrated
   in the same wave; the language is versioned, so old scripts are not silently reinterpreted.
6. **Files and documents wave.** Class `file_path`. Applied with `git mv` in the wave that owns the file:
   a source file inside its module wave, a document inside the documentation wave. Links, `include_str!`
   paths, fixture paths and the allowlist's six frozen examples move with it.

A row whose target equals the source is consumed by no wave. It exists so that the check can answer "and
this one?" without inventing an answer at rename time.

Two tools apply a wave. `scripts/rename.sh --map` renames Rust and TypeScript identifiers through the
language tools, and takes `--allow-published` when the wave renames a published name on purpose: the flag
bypasses that one refusal and prints the class and the reason of every name it accepts, while an invalid
identifier, a Portuguese target and an unsafe rename stay refused. `scripts/english-codemod.py` applies
the same map where a name is text that no language server owns — SQL, JSON, TOML, YAML, shell, Python,
HTML and the code spans and fenced blocks of the documentation — with `--check` to review the plan
without writing and `--apply` to write it; it skips `console/src/i18n/pt-BR/` and the `term` and
`file_path` rows, which belong to the language tools and to `git mv`.

## What `--validate` refuses

`python3 scripts/english-names.py --validate` exits non-zero on:

- a duplicate source, naming both lines;
- an empty source, target or `where`;
- a class outside the 18 above, or a target that does not fit its class shape;
- a Portuguese word in the target;
- a `flow_keyword` target that is a reserved word, unless the row keeps the name;
- a published allowlist entry, a published name of the inventory, a flow word or IR key, a Portuguese
  file path, a `POPH_*` variable or a `poph_*` metric with no row.

It prints the row count, how many rows rename, the collisions and the total per class.

`--lookup NAME` prints the row of one source and exits 1 when the map has no such source. That is what a
wave uses when it meets a name it does not recognise: no row means the name is not Portuguese, or the
dictionary is incomplete and must be fixed before the rename. A source that starts with a dash is passed
as `--lookup=--de`, so argparse does not read it as an option.

Inputs are read the way the other gates read them: the inventory comes from `scripts/glossary-terms.py`
(imported, not copied), the file list from `git ls-files`, and the Portuguese dictionary from
`scripts/glossary-map.txt`. So a file hidden by `.git/info/exclude` on one machine cannot make the verdict
differ from a clean clone's.

## Decisions

Names whose English was genuinely a choice, and the reason:

- **`all_of` / `any_of` / `not_`** for `e` / `ou` / `nao`: the reserved words `and`, `or` and `not` are
  out, and these read as values of a rule (`se = all_of(...)`).
- **`condition` / `then` / `otherwise`** for `se` / `entao` / `senao`: `if` and `else` are reserved, and
  these three are the keyword arguments of `decisao(...)` in the language.
- **`greater` / `less`** for `maior` / `menor`: the comparators of the language, named after what they
  compare rather than `bigger`/`smaller`.
- **`sync_calendar`** for `sincronizar_agenda`: the crate already calls the effect `SyncCalendar`; the
  dictionary follows the code's English instead of inventing `synchronize_schedule`.
- **`alvo`→`target` while `destino_mudou`→`destination_changed`**: the term dictionary renders both
  Portuguese words as `target`; the IR distinguishes the destination of a transition from the target a
  change touches, so the destination keeps its own word.
- **`enable` / `disable`** for `ligar` / `desligar` (and `poph matrix ligar` → `poph matrix enable`):
  `link` belongs to `vincular`, and the Matrix commands turn a module or a space on and off.
- **`registration`** for `registro` in `poph matrix registro` and `POPH_MATRIX_DEV_REGISTRO_H`: the
  command talks to the Synapse registration endpoint, not to a record.
- **`--from` / `--to`** for `--de` / `--para` in `poph flow diff`: the flags delimit a revision range,
  and `of`/`for` would be a literal and wrong translation.
- **`current_node` / `max_nodes`** for `no_atual` / `max_nos`: `nos` and `no` are also English words the
  allowlist keeps, so the node sense is decided per name, never by a blanket rule.
- **`external_id`, `format_version`, `accepted_kinds`, `transfer_body`, `*Data`** for
  `external_id`, `versao_formato`, `accepted_types`, `CorpoTransferencia`, `Dados…`: the modifier moves to
  the front, which is where English puts it.
- **`format`** for both `formatar` and `formato`: the only collision between two renamed sources, and the
  one the `where` column justifies.
- **`in` for the word `em`**, while the allowlist keeps the CSS unit `em`: the row is about the
  preposition inside a name, and a CSS length is not an identifier term.
- **`poph-extractor`→`poph-extractor` and `plugin-fixtura`→`plugin-fixture`, `README.md`→`README.md`, `docs/MATRIX_*` for `MATRIZ_*`**: the
  file paths follow the term dictionary and the one spelling the project already uses.

## Maintenance

Adding a name is two steps: write the row (`source`, `target`, `class`, `where`) and run
`python3 scripts/english-names.py --validate`. A row that renames a published name also has to appear in
the wave that applies it, because the allowlist of `scripts/allow-names.txt` is generated from the
inventory and the inventory only changes with the wave.

## Known limits

- The dictionary covers names, not prose. Product text (error messages, log text, prompts, the Console UI,
  test data) is Portuguese and stays Portuguese; `console/src/i18n/pt-BR/` is untouched.
- Coverage is a lower bound for `file_path`: a path is recognised as Portuguese through the term
  dictionary, so a path built from a Portuguese word the dictionary does not know is not demanded by
  `--validate` (it is still absent from the map only if it was missed by hand).
- The map lists the names the outside sees plus the words, the tracing fields and the paths. Internal Rust
  and TypeScript identifiers are renamed term by term from `scripts/glossary-map.txt` by the module waves;
  listing every function here would copy the term dictionary without deciding anything new.
- A row does not say how to migrate stored data. The wave that applies a `flow_keyword` or a database
  class owns that migration and its proof.
