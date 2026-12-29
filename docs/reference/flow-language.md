# POP Harness flow language (backend)

Version 1.0 · 21/11/2026 · task **FX-02** · internal specification of the Flows and Cases module
Status: **specification of the dialect**, of the IR schema and of the diagnostic list. The implementation follows this document.

This document is the reference of the language: the dialect, the compiled structure (IR) and the diagnostics. Final version (FX-38). The module is implemented; what was done and tested is in [`flows-and-cases.md`](../concepts/flows-and-cases.md). It describes **only the backend**: the Console UI does not change.

## 0. On one page

1. **One file = one flow**, written in Starlark (a subset of Python), with declarations at file level: `flow(...)`, `step(...)`, `decision(...)` and `send_document(...)`. `def` only for pure rules.
2. **The script describes; the engine executes.** Nothing "waits for the customer's answer" inside the script: the state (current step, filled fields, history) stays in the database (`flow_executions`, `flow_execution_steps`) and the engine reads the IR to decide the next step.
3. **Two evaluations, with different limits:** the *load* (once, when publishing or opening the revision) collects the declarations and builds the IR; the *rule* (on every decision) evaluates only combinators in native Rust or one `def` in Starlark, with a short deadline.
4. **The IR is the compiled structure in JSON** (`schema_version = 1`), kept next to the text in the revision. The IR never stays in memory as JSON: the engine deserialises it into structs and recompiles the `def`s.
5. **Every configuration has a written effect** in the "you configure → what happens in the service" table of each declaration (§4).
6. **Every error has a code, line, column and suggestion** (§10). Publishing only happens without any error; warnings do not block.
7. The complete example flows are in [`tests/flows/examples/`](../../tests/flows/examples) and are validated on every run (§11).

## 1. Scope and relation to the rest of the module

**Inside this document:** the dialect, the meaning of each declaration, the data types of an execution, the rules and combinators, the message variables, the IR schema, the shape diagnostics (with what blocks the publication) and the planned differences in relation to POP Atende.

**Outside (each one in its own task):** how the Jev chooses the flow (G9, FX-22), the step advance and effect engine (FX-11 to FX-21), the routes (FX-27), the tables (FX-05/06), the diff between revisions (FX-28), the formatter (FX-29) and the editing UI (future specification).

**Maintainer decisions that this document obeys** (21/11/2026):

| # | Decision |
|---|---|
| D1 | Limits: source ≤ **32 KB** (refused before compiling); heap **64 MB**, ticks **5,000,000** and depth **128** on the load; deadline **1 s** to compile and **200 ms** to evaluate a rule. `while` and `**` do not exist in Starlark: the abuse example is `"x" * 1000000000`. |
| D2 | The combinators (`equal`, `all_of`, …) are declarative IR evaluated in native Rust, **without** going through Starlark. Only the `def`s run in Starlark, at runtime. |
| D3 | Globals: the list is closed and **does not include** `fail`, `getattr`, `hasattr`, `dir` nor `type`. There is no clock, network, file nor random. |
| D4 | IR: `schema_version = 1`, top level with `flow{id,name,description}`, `trigger{when,not_when,examples}`, `start`, `steps[]`, `decisions[]`, `ends[]` and `defs[{name,source}]`; ids in text; rules serialisable in JSON; future change only **additive**. |
| D5 | Two separate actor types: **action actor** (`agent` \| `attendant`) and **event actor** (`agent` \| `attendant` \| `system` \| `jev` \| `admin`). The IR has no single ambiguous "actor" field. |
| D6 | The end of a flow **does not** close the Case; it only closes with `end(ends_service=True)`, whose default is `False`. The G8 (farewell to the customer) does not close the service. |
| D7 | Numbers measured in FX-01 enter the document: **92.8 kB** of RAM per flow of 40 nodes, **p95 of 1.7 µs** per rule, **+5.03 MiB** of binary. |

**Measured numbers** (measured in the FX-01 prototype): 92.8 kB per flow of 40 nodes (frozen module + IR in text); p95 of 1.7 µs to evaluate an already loaded rule; +5.03 MiB of release binary. With the cap of 60 nodes (`flows.max_nodes`), the estimate per flow is around **140 kB**; the RAM target of the loaded revisions remains the one of the PRD (§9, `revision_cache_mb = 16`).

## 2. How the script is used

The use case asks for two opposite things: **follow the flow exactly** and **last for days** (the customer disappears and comes back). That is why the script is **declarative**: it describes steps, fields, actions, decisions and ends; the database is what keeps the state.

```
script (.star)  ──compile──►  IR (JSON, schema_version 1)  ──deserialise──►  engine structs
      │                              │                                              │
      └── published revision ────────┘                     execution (database) ◄───┘
                                                            current step + data + history
```

- **On publication** (`POST /flows/{id}/publish`) and on every opening of a revision, the engine compiles the text, checks that the generated IR is **equal** to the stored IR (`ir_divergent` if it is not) and only then uses it.
- **During the service**, each action of the agent or of the attendant becomes a write in the database; each decision evaluates a rule; each step change writes data and an event.
- **The script is never executed "in the middle" of the conversation**: there is no `wait_response()`, no wait loop and no state in memory. That is why a server crash does not lose the flow.

## 3. The dialect

### 3.1 What a flow file is

- Extension convention `.star`, UTF-8, up to **32 KB** (32,768 bytes). Above that the file is refused before any compilation (`FLX02`).
- **One file, one flow.** `flow(...)` appears exactly once (`FLX10`).
- **At file level there are only declarations:** calls to `flow`, `step`, `decision` and `send_document`, plus the rule `def`s. Any other item — assignment (`x = ...`), `for`, `if`, `class`, `import`, loose expression (`x = "a"` or `1 + 1`), loose comment outside `#` — is refused (`FLX05`).
- **Free text with accents; identifier without accents.** `id` is `[a-z][a-z0-9_]*`, from 2 to 64 characters (`FLX13`). Labels, instructions, messages and descriptions accept accents and punctuation.

### 3.2 Allowed and forbidden

| Construction | Situation | Why |
|---|---|---|
| Declaration call at the top (`flow`, `step`, `decision`, `send_document`) | **allowed** | it is the shape of the flow |
| `def name(data):` | **allowed**, only for a pure rule, with one argument called `data` | advanced rule that the combinator does not express |
| `if`, `for`, `return`, `and`, `or`, `not`, `in`, `len`, `.get(...)`, comparison, arithmetic | **allowed inside `def`** | rule body |
| `load(...)` | **forbidden** | it would import code from outside the flow |
| `while` | **does not exist in Starlark** | an infinite loop would be the obvious form of abuse |
| `**` (exponent) | **does not exist in Starlark** | same |
| `lambda`, `class`, `try`/`except`, `raise`, `import` | **forbidden** | they have no place in a declarative flow |
| f-string (`f"..."`) | **forbidden** | the flow interpolation is `{step.field}` (§7); two syntaxes would confuse the author |
| Recursion (direct or indirect) | **forbidden** | the depth limit (128) turns it into an error, not an infinite loop |
| `print`, `open`, `time`, `random`, `os`, `socket`, `eval`, `exec`, `compile`, `getattr`, `hasattr`, `dir`, `type`, `fail` | **nonexistent** | `FLX07`; there is no clock, network, file, random nor introspection |
| `struct`, `record`, `enum`, `set`, `json`, `breakpoint` | **nonexistent** | unnecessary surface to describe a flow |

### 3.3 The closed list of names the author reaches

Every name a script may use, and nothing beyond that. The compiler registers **exactly** this list in the script environment; a test of FX-10 fails if the list changes without this table changing with it.

| Category | Names | What it is for |
|---|---|---|
| Declarations | `flow`, `step`, `decision`, `send_document` | structure of the flow and its components |
| Declaration values | `trigger`, `field`, `action`, `end`, `function`, `document_value` | parts of a declaration |
| Effects | `message_to_customer`, `notify_whatsapp`, `forward`, `sync_calendar` | what happens outside the flow |
| Combinators | `equal`, `different`, `greater`, `less`, `contains`, `empty`, `all_of`, `any_of`, `not_` | declarative rule |
| Constants | `True`, `False`, `None` | values |
| Pure functions (only inside `def`) | `abs`, `all`, `any`, `bool`, `dict`, `enumerate`, `float`, `int`, `len`, `list`, `max`, `min`, `range`, `reversed`, `sorted`, `str`, `tuple`, `zip` | rule calculation |

**There is no clock, network, file nor random.** The script is deterministic: the same text produces the same IR, always (proven in FX-01: two runs and two threads with the same result).

### 3.4 Limits

| Limit | Value | Where it applies | Configuration |
|---|---|---|---|
| Source size | 32,768 bytes | before compiling | `flows.max_source_bytes` (fixed at 32 KB in this version) |
| Load heap | 64 MB | compile/publish | internal |
| Load ticks | 5,000,000 | compile/publish | internal |
| Call depth | 128 | load and rule | internal |
| Load deadline | 1 s | compile/publish | internal |
| Ticks of a rule | 10,000 | evaluate `def` | `flows.max_rule_ticks` |
| Heap of a rule | 1 MiB | evaluate `def` | `flows.max_rule_heap` |
| Deadline of a rule | 200 ms | evaluate `def` | internal |
| Chained decision jumps | 10 | execute | `flows.max_decision_jumps` |
| Nodes per flow (steps + decisions + ends) | 60 | publish | `flows.max_nodes` |
| Data of an execution | 64 KB | execute | `flows.max_data_bytes` |
| Flows released per agent | 20 | permission/G9 | fixed in this version |

**Known Starlark trap (measured in FX-01):** the heap limit is checked *after* the allocation. A single huge allocation (`"x" * 1000000000`) reaches ~2 GB of RSS and what cuts it is the deadline, not the heap; loops (concatenation, list, recursion) are contained in tens of ms and tens of MB. That is why the requirement is that the deadline be short and that the compilation on publication run in a worker with `RLIMIT_AS` (PRD §11; the design is FX-10's).

### 3.5 A valid example and an invalid example (dialect)

Valid — the smallest possible flow file:

```python
flow(
    id = "triagem_rapida",
    name = "Quick triage",
    start = "opening",
    trigger = trigger(
        when = "The customer wants to speak to a person.",
        not_when = "The customer accepts being served by the agent.",
        examples = ["I want to talk to an attendant"],
    ),
)

step(
    id = "opening",
    name = "Opening",
    actions = [action("forward", "Speak to a person", goes_to = "human")],
)

step(
    name = "Waiting for the attendant",
    name = "Waiting for the attendant",
    actors = ["atendente"],
    actions = [action("served", "Served", actor = "atendente", goes_to = end("completed"))],
)
```

Invalid — `while` does not exist, `load` is forbidden and assignment at the top is not a declaration:

```python
counter = 0                      # FLX05: only declarations are allowed at the top level
load("other.star", "help")       # FLX03: `load` is forbidden in the dialect
def spins(data):
    while True:                   # FLX03: `while` does not exist
        pass
```

## 4. The declarations

Conventions of this section: **positional** = argument without a name, in the order shown; **named** = `key = value`. Only the listed arguments exist: any other gives `FLX12` (that is how a mistyped `obrigatorioo` appears at once, and not in silence).

**The value of an argument is always a literal** — text in quotes, number, `True`/`False`/`None`, list of literals, or a declaration call (`field(...)`, `action(...)`, `end(...)`, `trigger(...)`, a combinator). A calculated expression (`"a" + "b"`, `"x" * 3`, f-string, indexing) gives `FLX06`: calculate the value before writing the flow. Calculation exists only inside `def`.

Each declaration accepts **one** form of call, the one of the examples: `field`, `action`, `end`, `message_to_customer`, `forward` and the combinators receive the first arguments by position; `flow`, `step`, `decision`, `trigger` and `notify_whatsapp` are all named; `sync_calendar` receives the operation by position and the rest by name. The other form is `FLX12`.

### 4.1 `flow(...)` — the header of the flow

```python
flow(
    id = "schedule_visit",
    name = "Book a visit",
    description = "Books a technical visit at the customer's address.",
    start = "collection",
    trigger = trigger(...),
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` | text (id) | yes | — | identifies the flow in the organisation; it becomes the `slug` and appears in the name of the tools and in the API. It does not change after being published (swapping the `id` creates another flow) |
| `name` | text | yes | — | readable name, shown to the attendant and in the G9 catalogue |
| `description` | text | no | empty | one sentence for the catalogue; it does not go to the customer |
| `start` | text (step id) | yes | — | the step in which the execution starts |
| `trigger` | `trigger(...)` | yes | — | the text the Jev uses to decide whether the flow starts (§4.2) |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the key of the flow in the org; the agent only uses the flow after it is released, and the `id` is what the permission and the G9 carry |
| `name` | it appears in the Jev catalogue, in the prompt block and in the Console |
| `description` | it appears in the catalogue and in the lists; it is never sent to the customer |
| `start` | it defines the first step; without it the file does not publish |
| `trigger` | it is the only text the Jev reads to decide to start; without it the flow does not enter the G9 |

Valid: the example above. Invalid:

```python
flow(
    id = "Schedule Visit",          # FLX13: id with a space and an uppercase letter
    name = "Book a visit",
    # missing `start`             # FLX11: required argument missing
    trigger = trigger(...),
)
```

### 4.2 `trigger(...)` — when the flow should start

```python
trigger(
    when = "The customer wants to book, reschedule or cancel a technical visit.",
    not_when = "They only want to know the price or the deadline, without asking for a visit.",
    examples = ["I wanted to book a visit", "can you come here tomorrow?"],
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `when` | text ≤ 400 characters (recommended) | yes | — | positive criterion of the G9: the situation in which the flow serves |
| `not_when` | text ≤ 400 | no (warning `FLX57` if missing) | empty | negative criterion; it prevents the flow from capturing a similar but wrong conversation |
| `examples` | list of 1 to 5 texts | no (warning `FLX56` if missing) | `[]` | 2 or 3 typical lines of the customer; it improves the Jev's choice |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `when` | it enters the G9 options as a criterion; it is what the Jev compares with the conversation |
| `not_when` | same, as an exclusion criterion |
| `examples` | they enter the same G9 criterion, as speech samples |
| (any field) | without a flow released to the agent or with the engine off, none of this is read: the G9 does not ask |

This text **is not sent to the customer** and **does not interpolate a variable** (`FLX26`).

Valid: the example above. Invalid:

```python
trigger(
    whenn = "The customer wants to book.",   # FLX12: unknown argument
)                                          # FLX11: `when` missing; FLX56 and FLX57 are warnings
```

### 4.3 `step(...)` — one step of the service

```python
step(
    id = "collection",
    name = "Coletar data",
    instruction = "Ask for the address and the preferred period. One question at a time.",
    actors = ["agente"],
    fields = [field("address", "Full address", required = True)],
I will note down some details for the visit.],
    actions = [action("confirm", "Complete data", requires = ["address"], goes_to = "confirmation")],
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` | text (id) | yes | — | identifies the step in the flow (and in the variables `{step.field}`) |
| `name` | text | yes | — | short name that the agent and the attendant see |
| `instruction` | text ≤ 1000 (recommended) | no | empty | what the agent should do in this step; it enters the volatile block of the prompt |
| `actors` | list of `"agent"` \| `"attendant"` | no | `["agent"]` | **who may execute an action** in this step |
| `fields` | list of `field(...)` | no | `[]` | data the step collects |
| `actions` | list of `action(...)` | no (warning `FLX51` if empty) | `[]` | the exits of the step |
| `on_enter` | list of effects | no | `[]` | what fires on entering the step, before any of its fields is filled |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the value that appears in `{step.field}` and where `goes_to`/`then`/`otherwise` point |
| `name` | it appears in the prompt and in the Case history; the customer does not see it |
| `instruction` | it guides the agent in the step; it is a volatile part of the prompt (it does not enter the stable prefix, so as not to break the cache) |
| `actors` | it defines who manages to act; an action of an actor not listed is refused in the validation (`FLX19`) |
| `fields` | each field becomes something to ask; only a value of the right type is accepted (§5) |
| `actions` | they are the only exits of the step; asking for a nonexistent action returns an error with the list of valid actions |
| `on_enter` | it fires **on entering** the step — the message leaves even before the step is filled; a variable of the step itself here comes out empty (warning `FLX63`) |

Valid: the example above. Invalid:

```python
step(
    id = "collection",                        # FLX13 if the id has an uppercase letter or a space
    # missing `name`                        # FLX11
    actors = ["customer"],                 # FLX19: customer is not an actor; use agent or attendant
    fields = [field("zip", "ZIP", kind = "option")],   # FLX18: option without options
    actions = [action("complete", "Complete", requires = ["address"], goes_to = "end_x")],  # FLX17 and FLX15
)
```

### 4.4 `field(...)` — a datum the step collects

```python
field("address", "Full address", kind = "text", required = True)
field("period", "Period", kind = "option", options = ["morning", "afternoon"])
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` (positional) | text (id) | yes | — | name of the field inside the step; it is the second piece of `{step.field}` |
| `label` (positional) | text | yes | — | what the agent uses to ask and the attendant sees |
| `kind` | `text` \| `number` \| `data` \| `boolean` \| `option` \| `attachment` | no | `text` | validates the value the agent records (§5) |
| `required` | boolean | no | `False` | marks the field as necessary for the step to be complete |
| `options` | list of texts (2+) | only when `kind = "option"` | `[]` | the accepted values; any other is refused |
| `help` | text | no | empty | hint for whoever edits the flow (future UI); the engine ignores it |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the key of the value in `data` and in the message variables |
| `label` | it becomes the agent's question; the customer sees what the agent writes, not the raw label |
| `kind` | a value outside the type is **refused with the list of errors** (nothing is written halfway) |
| `required` | it appears in the field check; an action that `requires` the field only passes with it filled |
| `options` | the agent only accepts one of the values; `equal(...)` against a value outside the list becomes a warning (`FLX54`) |
| `help` | no effect in the service |

Valid: the two examples above. Invalid:

```python
field("cep", "CEP")                                   # valid: text type, optional
field("zip", "ZIP", kind = "phone")                # FLX20: unknown kind
field("turn", "Turn", kind = "option")               # FLX18: option needs 2 options or more
field("turn", "Turn", kind = "option", options = ["morning", "morning"])   # FLX18: repeated option
field("name", "Name", required = "yes")            # FLX06: `required` is a boolean
field("name", "Name", obrigatorioo = True)            # FLX12: unknown argument
```

### 4.5 `action(...)` — an exit of the step

```python
action(
    "confirm",
    "Complete data",
    requires = ["address", "period"],
    goes_to = "confirmation",
    actor = "agente",
    effects = [notify_whatsapp(to = "5521999990000", message = "Order {collection.address}")],
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` (positional) | text (id) | yes | — | name of the action in the step; it is what the agent calls in `fluxo_executar_acao` |
| `label` (positional) | text | yes | — | readable description, used by the agent and by the attendant |
| `goes_to` | step id, decision id or `end(...)` | yes | — | where the execution goes when the action is executed |
| `requires` | list of field ids **of the step itself** | no | `[]` | fields that need to be filled for the action to be valid |
| `actor` | `"agent"` \| `"attendant"` | no | empty = any actor of `actors` | restricts who may execute this action |
| `effects` | list of effects (§4.9) | no | `[]` | fires a message, notice or forwarding together with the action |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the name the model has to use; an invented name returns an error with the list of valid actions (there is no hidden transition) |
| `label` | it appears in the list of actions the agent receives in the prompt |
| `goes_to` | the execution changes step/decision in the same write; `end(...)` concludes the execution |
| `requires` | with a missing field, the action is refused and the answer says **exactly which ones are missing** |
| `actor` | an action restricted to the attendant cannot be executed by the agent, and vice versa |
| `effects` | they are fired **after** the transition is accepted; an effect failure does not undo the transition and becomes an event |

Valid: the example above. Invalid:

```python
action("confirm", "Complete data")                          # FLX11: `goes_to` missing
action("confirm", "Complete data", goes_to = "collection_x")   # FLX15: step that does not exist
action("confirm", "Complete data", goes_to = "confirmation", requires = ["zip"])   # FLX17: field does not exist in the step
action("confirm", "Complete data", goes_to = "confirmation", actor = "customer")  # FLX19: invalid actor
action("confirm", "Complete data", goes_to = "confirmation", effects = [send_email("x")])  # FLX05: unknown effect
```

### 4.6 `decision(...)` — a fork

```python
decision(
    id = "tipo_de_periodo",
    condition = equal("collection.period", "morning"),
    then = "visita_manha",
    otherwise = "visita_tarde",
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` | text (id) | yes | — | name of the decision; it is a valid destination of `goes_to` and of another branch |
| `condition` | combinator or `function("name")` | yes | — | the rule evaluated with the data of the moment |
| `then` | step id, decision id or `end(...)` | yes | — | destination when the rule is true |
| `otherwise` | step id, decision id or `end(...)` | yes | — | destination when it is false |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `condition` | it is evaluated on every pass, **with the data already recorded**; it keeps no result |
| `then` / `otherwise` | the engine follows the branch in the same transaction and writes the event `decision_resolved` with the result |
| (chaining) | a decision that leads to another decision is followed up to **10 jumps**; above that the execution fails (`FLXR04`); a cycle between decisions is refused on publication (`FLX23`) |
| (going back to a step) | a decision may go back to a step already visited — the history per step keeps each visit |

Valid: the example above. Invalid:

```python
decision(id = "classify", condition = "affects_now == yes", then = "urgent", otherwise = "normal")   # FLX19: `condition` is not a combinator nor `function(...)`
decision(id = "classify", condition = equal("report.zip", "1"), then = "urgent", otherwise = "normal")  # FLX22: field does not exist
decision(id = "classify", condition = function("serious_problem"), then = "urgent", otherwise = "normal")        # FLX19: `def` does not exist
decision(id = "classify", condition = all_of(equal("report.affects_now", "yes")), then = "urgent", otherwise = "normal")  # FLX21: `all_of` with 1 argument
decision(id = "a", condition = function("grave"), then = "b", otherwise = "b")   # valid
decision(id = "b", condition = function("grave"), then = "a", otherwise = "normal")   # FLX23: cycle a → b → a
```

### 4.7 `end(...)` — the closing of the execution

`end(...)` is not a top-level declaration: it is a **value** used in `goes_to`, `then` or `otherwise`. Every end used in the file appears in `ends[]` in the IR, in the order of the first appearance.

```python
end("completed", result = "Visit booked")
end("completed", result = "Visit booked", ends_service = True)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` (positional) | text (id) | yes | — | name of the outcome; it appears in the result of the execution |
| `result` | text | no | empty | summary written in `flow_executions.result` and in the Case history |
| `ends_service` | boolean | no | `False` | `True` **also** closes the service: it closes the conversation and the Case in the same operation |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id`/`result` | they appear in the Case history and in the metrics; the customer does not see them |
| `ends_service = False` (default) | the execution stays `completed`; the conversation **continues** with the agent, without an active flow — the customer may enter another flow in the same Case |
| `ends_service = True` | closes the service: it closes conversation and Case and records `closed_by = flow`; the customer's next message opens another conversation and another Case |
| (no reachable end) | what appears is `FLX51` (step without an action, the common case) or `FLX52` (unreachable step): there is no diagnostic of "a flow that never ends". A cycle of steps (always going back to the same step) is accepted by the compiler and only stops in the service |

Valid: the examples above. Invalid:

```python
end("completed", closes = True)          # FLX12: unknown argument
end("completed", ends_service = "yes")   # FLX06: it has to be True/False
action("ok", "Ready", goes_to = end("x", result = "a"))
action("ok2", "Ready", goes_to = end("x", result = "b"))   # FLX16: same `end` with different arguments
```

### 4.8 Combinators

The combinators build the **declarative IR** of the rule. They execute nothing in Starlark: whoever evaluates is the engine in native Rust (D2). That is what gives the measured latency (p95 1.7 µs) and what lets the future UI edit the logic without understanding code.

| Combinator | Form | True when |
|---|---|---|
| `equal` | `equal("step.field", "value")` | the value of the field, in canonical text (§5), is equal to the value — without leading or trailing spaces |
| `different` | `different("step.field", "value")` | the canonical value is different |
| `greater` | `greater("step.field", "10")` | the numeric value is **greater**; a field that is not `number` generates warning `FLX60` and the test is false if the text is not a number |
| `less` | `less("step.field", "10")` | same, smaller |
| `contains` | `contains("step.field", "atras")` | the field contains the segment, **ignoring case and accents** |
| `empty` | `empty("step.field")` | the field was not filled, is null or has only spaces |
| `all_of` | `all_of(a, b, ...)` | every condition true (2 or more) |
| `any_of` | `any_of(a, b, ...)` | any condition true (2 or more) |
| `not_` | `not_(a)` | inverts (exactly 1 argument) |
| `function` | `function("name")` | calls the file's `def name(data)` and uses the `True`/`False` returned |

Combination rules: `all_of`/`any_of` may receive other combinators (free nesting, inside the 200 ms deadline); `function` may enter at any point; the field is always `step.field` (`FLX21` if it is not) and the step and the field have to exist (`FLX22`).

Valid:

```python
decision(
    id = "prioridade",
    condition = all_of(
        equal("report.affects_now", "yes"),
        not_(empty("report.summary")),
        any_of(contains("report.summary", "stopped"), function("serious_problem")),
    ),
    then = "urgente",
    otherwise = "normal",
)
```

Invalid:

```python
equal("period", "morning")                 # FLX21: the step is missing (`collection.period`)
equal("collection.period")                   # FLX21: the value is missing
greater("collection.period", "10")             # valid, with warning FLX60 (the field is not a number)
not_(equal("collection.period", "morning"), equal("collection.period", "afternoon"))   # FLX21: `not_` receives 1
equal("collection.date", "2026-01-01")        # FLX22: field does not exist in the step
```

### 4.9 Effects

An effect is what happens **outside** the flow: talking to the customer, warning the team, sending the conversation to another department. They sit in `on_enter` of the step or in `effects` of the action.

| Effect | Form | What it does | Delivery |
|---|---|---|---|
| `message_to_customer` | `message_to_customer("text")` | sends fixed text to the customer, already interpolated | output queue of the conversation (`outbox`), after the turn answer; outside the turn, with a new `turn_id` |
| `notify_whatsapp` | `notify_whatsapp(to = "5521999990000", message = "text")` | sends a message to **another number** (team) | the flow's own queue (`flow_effects`), because the `outbox` is per conversation |
| `forward` | `forward("Logistics")` | transfers the conversation to the department (name in the org) | the same transfer operation of the turn; the Case **stays open** and the agent stops answering |
| `sync_calendar` | `sync_calendar("create", start = "{agendamento.data}", end = "{agendamento.end}")` | creates, updates or removes the Case's event in the calendar | the flow's own queue (`flow_effects`), delivered by HTTP to the calendar service configured for the organization: the private **pop-calendar** service is the current target, and a deployment may still configure the legacy target; the engine only interpolates and enqueues |

**Calendar delivery.** The effect goes to the calendar service declared for the organization in
`[http_effects]` (see [configuration.md](configuration.md#flow-effect-http-delivery)). The private
**pop-calendar** service is the current target and receives `POST /v1/effects` with
`Authorization: Bearer <per-organization ingress secret>`; a deployment may still configure the legacy
target. pop-calendar reads the Harness context through
`GET /v1/internal/calendars/context/{case_id}?effect_id=…` and `GET /v1/internal/calendars/agents`,
both behind the service scope `poph:calendar-context`.

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `message_to_customer` in `on_enter` | the customer receives the text on entering the step, **before** the agent answers |
| `message_to_customer` in `effects` of an action | the text leaves together with the transition the action caused |
| `notify_whatsapp` | the team receives it on the number indicated; `to` is required and needs a country code (`FLX28`) |
| `forward` | the conversation goes to the department; the person who takes over sees the Case open; the agent stops answering in that conversation (D12) |
| `forward("Logistics")` with the department stored with an accent | warning `FLX65` on publication (the name does not match) and effect `failed` in the service; the matching ignores case and leading/trailing spaces, but **does not** ignore accents |
| `forward` with a name that exists in two departments of the org | warning `FLX65` (the name does not say where to go) and effect `failed` in the service |
| `sync_calendar("create"...)` in `on_enter` | the event is born when the step is entered; use `on_enter` to create on the entry and `effects` of the action to create/update/remove on the exit |
| `sync_calendar` with a fixed `start` outside ISO 8601 with a time zone | error `FLX29` on publication (an interpolated value is only checked in production and in the receiver) |
| `sync_calendar("remove")` | removes the Case's event; it accepts no other argument (`FLX12`) |
| effect without a variable | warning `FLX58` (the team always receives the same text) |
| effect with a variable that does not exist | warning `FLX59` on publication; in the service, the segment comes out empty |
| delivery failure | the effect stays `failed` with attempts and an increasing wait; **the transition is not undone** and the case becomes an event in the Case |

Valid: the example of `confirm_delivery.star` (§11). Invalid:

```python
message_to_customer()                                          # FLX11: missing the text
notify_whatsapp(to = "123", message = "Order delivered") # FLX28: number without a country code
notify_whatsapp(to = "5521999990000", message = "Order delivered")  # valid, with warning FLX58
forward()                                                   # FLX11: missing the department
send_email("x")                                              # FLX05: unknown effect
message_to_customer("Hello {client.name}")                      # FLX25: `client.name` does not exist; use {client.peer}
sync_calendar("delete", start = "2027-01-10T18:00:00-03:00")  # FLX29: operation outside create/update/remove
sync_calendar("create")                                  # FLX11: missing `start`
sync_calendar("create", start = "10/01/2027 18:00")      # FLX29: it is not ISO 8601 with a time zone
sync_calendar("create", start = "2027-01-10T18:00:00-03:00", end = "2027-01-10T17:00:00-03:00")  # FLX29: end before start
sync_calendar("remove", title = "Visit")                # FLX12: remove accepts no other argument
```

**`sync_calendar(operation, ...)`**

| Argument | Rule |
|---|---|
| operation, positional | `create`, `update` or `remove`; anything else is an error (`FLX29`) |
| `start` | required in `create` and `update`; interpolated in production and it has to resolve to ISO 8601 **with a time zone** (`AAAA-MM-DDTHH:MM:SS-03:00`). A fixed value outside the format is error `FLX29`; an interpolated value is checked by the receiver |
| `end` | optional; same format and after `start` (a fixed value compared on publication, error `FLX29`). Absent, the receiver uses the duration of the template and, without it, 60 minutes |
| `title`, `location` | optional interpolated text; the receiver limits it to 200 and 500 characters |
| `executor` | public id of the executor, optional and interpolated |
| `remove` | accepts no other argument (`FLX12`) |

The IR keeps the effect additively, in schema version 1, with the six fields always present: `{"kind":"sync_calendar","operation":"create","start":"{agendamento.data}","end":null,"title":"Visit {case.id}","location":null,"executor":null}`. The deduplication key remains `<node>/<index>`: one declaration produces one effect per execution.

### 4.10 `send_document(...)` — a component that sends a document

`send_document(...)` declares a component at file level: a node with one input and one output that sends a document filled with the values mapped by `document_value(...)`. Components share the id namespace of steps and decisions; a destination may point to a component (`goes_to = "send_proposal"`), and components may point to steps, decisions, other components or `end(...)`. A component cannot be the `start` of the flow (`FLX35`). It counts in the node limit of 60.

```python
send_document(
    id = "send_proposal",
    name = "Send proposal",
    document = "file_proposal",
    message = "Here is your proposal.",
    values = [
        document_value("name", source = "collect.name"),
        document_value("plan", source = "collect.plan", equals = "annual"),
        document_value("validity", fixed = "30 days"),
        document_value("accepted", fixed = True),
        document_value("notes", blank = True),
    ],
    goes_to = "confirm",
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` | text (id) | yes | — | identifies the component; it shares the namespace of step and decision ids (`FLX13`, `FLX14`) |
| `name` | text | no | empty | readable name shown in the editor and in the history; the `name` key is always present in the IR |
| `document` | text | yes | — | id of the document file to send; missing or empty is `FLX30` (the existence and type of the document in the organisation are checked on projection and publication: `FLX31`) |
| `message` | text | no | `null` | optional text sent together with the document; it does not interpolate |
| `values` | list of `document_value(...)` | no | `[]` | mapping of the document fields; each field has a single entry and an explicit source |
| `goes_to` | step, decision, component or `end(...)` | yes | — | where the execution goes after the component |

**`document_value(field, ...)`**

The first positional argument is the document field key (for example `"name"`). Exactly one of the three sources is required; `equals` only applies together with `source`:

| Form | Source in the IR | When to use |
|---|---|---|
| `document_value("name", source = "collect.name")` | `{"kind": "collected", "path": "collect.name"}` | the value collected in a field of a previous step |
| `document_value("plan", source = "collect.plan", equals = "annual")` | `{"kind": "collected_equals", "path": "collect.plan", "value": "annual"}` | mark a boolean field when an option field has that answer |
| `document_value("validity", fixed = "30 days")` | `{"kind": "fixed", "value": "30 days"}` | fixed text |
| `document_value("accepted", fixed = True)` (or `False`) | `{"kind": "fixed_mark", "value": true}` | fixed mark (checked or unchecked) |
| `document_value("notes", blank = True)` | `{"kind": "blank"}` | leave the field blank |

A declaration with no source, more than one source, `equals` without `source`, `blank = False`, an unknown argument, a wrong argument type (for example `values = 42`), a missing argument or a repeated field key is `FLX30`.

For `source` and `equals` origins, the compiler checks the path and the path's availability at the component:

- `step.field` with an unknown step or field, an invalid path, or a step that no path visits before the component, is `FLX33` (the field is not available before this point);
- a field available in a visited step on some path but not required in `requires` by every path to the component is the warning `FLX66` (the field may come out blank);
- an attachment field, or `equals` used with a field that is not `option`, is `FLX34`.

A visited step makes its fields **possible** even when the outgoing action does not require them. **Guaranteed** is narrower: only a field listed in `requires` of an action counts as guaranteed when the action leaves the step. An origin that is guaranteed is accepted, a possible origin that is not guaranteed gives the warning `FLX66` (the field may come out blank), and a field whose step no path visits before the component gives `FLX33`. `required = True` on the field alone does not guarantee the value, and a mapping in a component counts as a read of the field (no unused-field warning). A cycle formed only by components and decisions, without passing through a step, is `FLX35`. Document existence, PDF validity and whether every document field has a mapping (`FLX31`, `FLX32`) depend on the organisation and are checked on projection and publication.

## 5. Field types and the data of an execution

The data stays in `flow_executions.data_json`, in the format `{"step": {"field": value}}` (the same format POP Atende uses in `metadata_json`, which the rules already read). `def` receives exactly that dictionary.

| Type | Value kept | Canonical text (used by `equal`, `contains`, variable) | Observation |
|---|---|---|---|
| `text` | string | the string itself, without leading or trailing spaces | customer text is **data**, never an instruction |
| `number` | JSON number | `123`, `12.5` (decimal point, no trailing zero) | `greater`/`less` only apply here |
| `data` | ISO 8601 string (`AAAA-MM-DD` or `AAAA-MM-DDTHH:MM:SS-03:00`) | the string itself | `data` comparison is by instant; `equal` compares the text |
| `boolean` | `true` / `false` | `sim` / `nao` | in the script, `equal(..., "sim")`, `"nao"`, `"true"`, `"false"`, `"1"` and `"0"` are accepted and normalised |
| `option` | string with the **id of the option** | the id of the option | `options` is closed; a value outside is refused |
| `attachment` | object `{"name", "kind", "size"}` | `name` of the file | the content does not pass through the flow |

General rules:

- A value of the wrong type, an option outside the list or a field of another step: **refused with the list of errors**, nothing is written halfway.
- Above **64 KB** of `data_json`, the action is refused (`flows.max_data_bytes`).
- An empty field is absent: `empty("step.field")` covers not filled, `null` and only spaces.
- `contains` ignores case and accents (it is a search in customer speech); `equal` does **not** ignore them (it is a value comparison).

## 6. Rules: how they are evaluated

| | Combinator | `def` |
|---|---|---|
| Where the logic is | in the IR, as a JSON tree | in the script text, in Starlark |
| Who evaluates | the engine, in native Rust | Starlark, inside the deadline and the rule limits |
| Measured cost | p95 1.7 µs | ~same order, with the cost of a call |
| The future UI edits | yes, it is structure | no; it stays as advanced text |
| Determinism | total (declarative) | total (no clock/network/file/random) |
| Error in the evaluation | does not exist: missing field = empty | `FLXR01`/`FLXR02`/`FLXR03`, execution `failure` |

**Contract of a rule `def`:**

```python
def serious_problem(data):
    summary = data.get("report", {}).get("summary", "").lower()
    return len(summary) > 200
```

- Name: normal id (`[a-z][a-z0-9_]*`), never equal to a reserved name of the dialect (`FLX24`).
- A single argument, called `data`.
- It returns `True` or `False`. Another value → `FLXR02` and execution `failure` (not "true by accident").
- It only reads `data` and uses the pure functions of the closed list (§3.3). It does not write: it is a rule, not an effect.
- It may contain `if`, `for`, `return`, `len`, `.get(...)`, comparison. It cannot have recursion.
- `function("name")` is the only way to use the `def` in a decision; calling `problem_grave(data)` in the script body is not allowed (there is no data on the load).

**Order of evaluation of a decision:** the engine reads the current data (snapshot of the execution), evaluates the tree, follows `then` or `otherwise`. Each pass writes the event `decision_resolved` with the result and the destination. If the destination is another decision, it repeats — up to 10 jumps (`FLXR04`). The execution does **not** stay in memory between turns.

### 6.1 Combinators: exact semantics

The combinators are IR and are evaluated in native Rust (`poph_flows::evaluate`), without going through Starlark. The field is always written `step.field`; outside that format the rule is `invalid_rule` (a defect of the author).

| Combinator | True when | Missing field / `null` |
|---|---|---|
| `equal(field, literal)` | the canonical text of the field (§5) is equal to the literal, without leading or trailing spaces. Boolean accepts `sim`/`nao`, `true`/`false`, `1`/`0`. A list is never equal | false |
| `different(field, literal)` | the opposite of `equal` | **true** (what does not exist differs from the literal) |
| `greater(field, literal)` / `less(field, literal)` | the field is a number and the comparison holds | false |
| `contains(field, literal)` | the canonical text contains the segment, ignoring case and accents; in a **list**, some item contains it | false |
| `empty(field)` | not filled, `null`, only spaces, or a list without items | **true** |
| `all_of(a, b, …)` / `any_of(a, b, …)` / `not_(a)` | what is expected, with short-circuit | they combine the results above |

Details the author needs to know:

- **`equal` is exact** (it distinguishes case, keeps accents); **`contains` normalises** both — it is a search in customer speech.
- **Nesting**: `all_of`/`any_of` receive two or more conditions, `not_` receives exactly one; outside that it is `invalid_rule` (`FLX21` already warns on publication when the IR comes from the text).
- **Depth**: the evaluation stops at **32 levels** with `invalid_rule`, instead of blowing the native stack. The published IR has at most `MAX_NODES` nodes, so that only happens with an IR written by hand.
- **Determinism**: the same rule with the same data gives the same result, always — there is no clock nor random on the path.

### 6.2 Number × text

| Situation | Result |
|---|---|
| Numeric field × numeric literal | compares by the number (`greater`, `less`) |
| **Text field that is a number** (`"12"`) × numeric literal | compares by the number: `"12"` is greater than `"9"` |
| Text field that **is not a number**, list, object or boolean | **false** (it is the `FLX60` warning on publication: the author probably got the field type wrong) |
| Literal that **is not a number** (`greater("x", "muito")`) | **error** `invalid_rule` — the rule could never be true, it is a defect of the author |
| `equal` between a field boolean and the literal `sim`/`nao`/`true`/`false`/`1`/`0` | compares by the normalised boolean |

### 6.3 How the `def` runs (deadline, isolation and cost)

- The script is loaded **once** (`poph_flows::rules::RuleEvaluator::new`) and the frozen module serves every rule of that pass — one load per revision, not one per node.
- The `def` receives the data as a **concrete dictionary**: what the customer wrote enters as a **value**, never as code. There is no `eval`, and the dialect does not reach a clock, network, file nor random (§3.3).
- Rule limits: **10,000 ticks**, **1 MiB** of heap, **128** of stack and a **200 ms** deadline.
- **The Starlark deadline is not preemptive**: a single huge allocation happens before the heap check. That is why the `def` (and the load of the script) runs in its own thread, and the caller waits at most the deadline plus a margin of **25 ms**; if it is exceeded, the rule answers `rule_limit` at once and the abandoned thread ends on its own. It is what guarantees the service turn even with a pathological script published.
- Cost measured on this station with `cargo test -p poph-flows --release --test rules p95 -- --nocapture`: combinators **p50 0.20 µs / p95 0.21 µs** and `def` with thread and deadline **p50 32 µs / p95 47 µs**; in the test build (the one of the CI), combinators **p50 2.8 µs / p95 2.9 µs** and `def` **p50 115 µs / p95 147 µs**. The cost of the `def` is almost all the thread with the deadline; both stay below the target of **200 µs p95** measured in FX-01 and far below the 200 ms ceiling. In the FX-01 spike (release, module already loaded) the combinator measured p95 1.7 µs.

### 6.4 What the engine does with the error

A rule error does **not** bring down the process nor the turn, and becomes one of two API codes:

| Situation | Error | Execution failure | Outcome |
|---|---|---|---|
| `function` without `def`, `def` that returned something that is not `True`/`False`, `def` that crashed (missing key, division by zero), literal that is not a number, field outside the `step.field` format | `invalid_rule` (HTTP 400) | `FLXR01`/`FLXR02` | execution `failure`, Case **open** |
| ticks, heap, call stack or deadline exceeded | `rule_limit` (HTTP 400) | `FLXR03` | execution `failure`, Case **open** |

Whoever marks the execution as `failure` and writes the event `execution_failed` is the engine (FX-14); the evaluation only returns the typed error. The same outcome applies to a cycle of decisions and to exceeding the jump cap (§6.5).

### 6.5 Decisions, end, abandonment and effects in the same pass

| What happens | In the service |
|---|---|
| the action leads to a decision | the decision is evaluated with the data already recorded and the branch is followed **in the same pass**, without an intermediate action; each resolved decision writes `decision_resolved` with the result and the destination |
| two or more decisions in a chain | followed up to the jump cap (`flows.max_decision_jumps`, 10 by default); past the cap, or going back to a decision already visited in the same pass (cycle), the execution stays `failure` with the reason in the history |
| the execution reaches a `end(...)` | the execution stays `completed`, with the `result` of the end, and writes `execution_completed`; only with `ends_service = True` does the engine **ask** for the closing of the service, and whoever closes conversation and Case is the writer |
| the agent or the attendant abandons (`fluxo_abandonar`) | the execution stays `abandoned` with the reason in the history, writes `execution_abandoned` and fires **no** effect at all; an abandonment without a reason is refused |
| effects of `actions[].effects` | they enter the queue **after** the transition is accepted, in the declared order |
| effects of `steps[].on_enter` | they enter the queue on entering the step, **before** any of its fields |

Each effect has a **key** that identifies it (`node + index`: `action:collection.confirm/0`, `step:collection/0`): the same transition repeated does not generate a second message. An effect that fails does not undo the transition (L11) — the queue tries again and the case becomes an event in the Case.

## 7. Variables in the messages

There are only three forms, and only in the texts that are sent:

| Variable | Worth | Example of use |
|---|---|---|
| `{step.field}` | the value of a field already recorded, in canonical text (§5) | `"Confirming o request {identificacao.request}."` |
| `{case.id}` | the id of the Case of the service | `"(case {case.id})"` for the team to locate it |
| `{client.peer}` | the identifier of the customer in the channel (on WhatsApp, the number) | `"Client {client.peer} asked for a callback."` |

Where they interpolate: `message_to_customer(text)`, `notify_whatsapp(message = ...)` and the arguments `start`, `end`, `title`, `location` and `executor` of `sync_calendar`. **In any other text** (`name`, `label`, `instruction`, `when`, `not_when`, `description`, `result`, `help`), `{...}` is an **error** (`FLX26`): those texts are read as they are by the agent, by the Jev and by the screens.

Behaviour:

- A step/field variable that **does not exist** in the flow: warning on publication (`FLX59`); in the service, it comes out **empty** (the PRD asks for a warning instead of silence, as it was in POP Atende).
- A field variable **not yet filled**: it comes out empty, and that is normal (the text is assembled at the moment of the send).
- A variable of the **step itself** in `on_enter`: it comes out empty by definition, because `on_enter` fires before the step is filled — warning `FLX63`.
- Invalid format (`{request}`, `{collection}`, `{client.name}`): error `FLX25`.
- Customer field text is **never** reinterpreted: if the customer writes `{case.id}`, that enters the datum as text and is not substituted.

## 8. The compiled structure (IR)

### 8.1 Schema rules

- `schema_version = 1`, at the top. The engine reads every published version; the number only changes on an incompatible change. `components` is additive and **absent from the JSON when empty**, so flows without components keep the same JSON and the same hash.
- **Future change only additive:** a new field is optional, with a defined default; no existing field changes meaning nor is reinterpreted. An unknown field in a newer IR is ignored with a warning in the log, never an error.
- IDs in text; rules serialisable in JSON (no free-text expression inside the IR — the free text stays in `defs[].source`).
- **One IR, one revision:** the IR lives in `flow_revisions.definition_json` next to `source` and `source_sha256`. The IR is not recalculated at execution: it is written on publication and recompiled only to check equality (`ir_divergent` if it diverges).
- **The IR does not carry an event actor.** What exists is `action_actors` (step) and `actor` (action), which answer "who may act here" (D5). The **event** actor of the Case (`agent`/`attendant`/`system`/`jev`/`admin`) is written in `case_events.actor_kind` at the moment of the event, not in the flow.

### 8.2 The schema, field by field

| Path | Type | Required | What it is |
|---|---|---|---|
| `schema_version` | number | yes | `1` |
| `flow.id` | text | yes | id of the flow (slug in the org) |
| `flow.name` | text | yes | readable name |
| `flow.description` | text | no | catalogue sentence |
| `trigger.when` | text | yes | positive criterion of the G9 |
| `trigger.not_when` | text | no | negative criterion |
| `trigger.examples` | list of texts | no | typical lines |
| `start` | text | yes | id of the entry step |
| `steps[].id` / `.name` / `.instruction` | text | id and name yes; instruction no | — |
| `steps[].action_actors` | list of `"agent"`/`"attendant"` | yes, default `["agent"]` | who executes an action |
| `steps[].fields[]` | list of field | no | see below |
| `fields[].id` / `.label` | text | yes | — |
| `fields[].kind` | `text`/`number`/`data`/`boolean`/`option`/`attachment` | yes | — |
| `fields[].required` | boolean | yes, default `false` | — |
| `fields[].options` | list of texts | no | only with `kind = "option"` |
| `fields[].help` | text | no | editing hint; no effect in the service |
| `steps[].actions[].id` / `.label` | text | yes | — |
| `actions[].requires` | list of texts | yes, default `[]` | fields of the step itself |
| `actions[].actor` | `"agent"`/`"attendant"`/`null` | yes, default `null` (any actor of the step) | — |
| `actions[].goes_to` | destination (below) | yes | where the action leads |
| `actions[].effects` | list of effect | yes, default `[]` | — |
| `steps[].on_enter` | list of effect | yes, default `[]` | — |
| `decisions[].id` | text | yes | — |
| `decisions[].condition` | rule (below) | yes | — |
| `decisions[].then` / `.otherwise` | destination | yes | — |
| `components[]` | list of component | no; absent from JSON when empty | components of the flow |
| `components[].kind` | `send_document` | yes | the component type; new kinds are added without changing the rest of the schema |
| `components[].id` / `.name` | text | id yes; name may be empty | — |
| `components[].document` | text | yes | id of the document file |
| `components[].message` | text or `null` | yes (`null` when absent) | optional message sent with the document |
| `components[].values[]` | list of `document_value` | yes, default `[]` | mapping of the document fields |
| `values[].field` | text | yes | document field key |
| `values[].source` | document source (below) | yes | how the field is filled |
| `components[].goes_to` | destination (below) | yes | where the component leads |
| `ends[].id` / `.result` | text | id yes; resultado may be `null` | — |
| `ends[].ends_service` | boolean | yes, default `false` | — |
| `defs[].name` | text | yes | name of the `def` |
| `defs[].source` | text | yes | the script excerpt, recompiled on the load |

In the IR **generated by the compiler** (FX-10), every field of this table appears, with the default materialised. The optional texts come out as `null` (`flow.description`, `steps[].instruction`, `fields[].help`, `trigger.not_when`, `ends[].result`, `actions[].actor`), the lists as `[]`, the booleans as `false` and `steps[].action_actors` as `["agent"]`. The example of §8.3 came from the spike validator, which omitted the empty keys — the production IR materialises the defaults, and it is that shape that goes to `definition_json` and that the recompilation has to reproduce byte by byte.

Two **order** rules, which make the serialisation comparable:

- `steps`, `decisions` and `defs` come out in the order of the script; `ends` in the order of the first appearance.
- The fields of each object come out in the order of the schema above (the IR uses no map anywhere).

The comparison of `load` (FX-10) is between the **canonical JSON** (compact, without spaces) of the stored IR and the one of the recompilation. Formatting of the file (indentation) does not count as divergence; any value, order or presence of a field does.

**Destination** (`goes_to`, `then`, `otherwise`, and what `end` becomes inside them):

```json
{"kind": "step",      "id": "confirmation"}
{"kind": "decision",  "id": "classify"}
{"kind": "component", "id": "send_proposal"}
{"kind": "end",       "id": "completed", "result": "Visit booked", "ends_service": true}
```

**Component** (inside `components[]`):

```json
{
  "kind": "send_document",
  "id": "send_proposal",
  "name": "Send proposal",
  "document": "file_proposal",
  "message": "Here is your proposal.",
  "values": [
    {"field": "name",     "source": {"kind": "collected",        "path": "collect.name"}},
    {"field": "plan",     "source": {"kind": "collected_equals", "path": "collect.plan", "value": "annual"}},
    {"field": "validity", "source": {"kind": "fixed",            "value": "30 days"}},
    {"field": "accepted", "source": {"kind": "fixed_mark",       "value": true}},
    {"field": "notes",    "source": {"kind": "blank"}}
  ],
  "goes_to": {"kind": "step", "id": "confirm"}
}
```

**Rule** (`condition`): one node per combinator. `field` is always `"step.field"` in text.

```json
{"kind": "equal",     "field": "report.affects_now", "value": "yes"}
{"kind": "different", "field": "collection.period",     "value": "morning"}
{"kind": "greater",     "field": "order.value",       "value": "1000"}
{"kind": "less",     "field": "order.value",       "value": "10"}
{"kind": "contains",    "field": "report.summary",      "value": "late"}
{"kind": "empty",     "field": "report.summary"}
{"kind": "all_of",         "args": [ ... ]}
{"kind": "any_of",        "args": [ ... ]}
{"kind": "not_",       "args": [ ... ]}
{"kind": "function",    "name": "problema_grave"}
```

**Effect:**

```json
{"kind": "message_to_customer", "text": "I will confirm the delivery of order {identification.order} with you."}
{"kind": "notify_whatsapp",  "to": "5521999990000", "message": "Order {identification.order} delivered (case {case.id})."}
{"kind": "forward",          "department": "Logistics"}
{"kind": "sync_calendar", "operation": "create", "start": "{agendamento.data}", "end": null, "title": "Visit {case.id}", "location": null, "executor": null}
```

`forward` keeps the **name** of the department; the department id at the moment of publication goes to `flow_revisions.resolutions_json` (the same mechanism foreseen in PRD §7.1). A department that does not exist in the org is a warning on publication and an effect `failed` in the service, with an event.

### 8.3 Real example: IR of `schedule_visit.star`

Below, the IR as the spike validator generated it (it omits the empty keys). The **production** shape, with the defaults materialised, is the golden one that the compiler test compares: `tests/flows/ir/schedule_visit.json` — it is that one that goes to `definition_json` and that the recompilation needs to reproduce:

```json
{
  "decisions": [],
  "defs": [],
  "steps": [
    {
      "actions": [
        {
          "requires": [
            "address",
            "period"
          ],
          "id": "confirm",
          "label": "Complete data",
          "goes_to": {
            "id": "confirmation",
            "kind": "step"
          }
        },
        {
          "id": "desistir",
          "label": "Customer gave up",
          "goes_to": {
            "id": "desistencia",
            "result": "Customer gave up",
            "kind": "end"
          }
        }
      ],
      "fields": [
        {
          "id": "address",
          "required": true,
          "label": "Full address",
          "kind": "text"
        },
        {
          "id": "period",
          "required": true,
          "options": [
            "morning",
            "afternoon"
          ],
          "label": "Period",
          "kind": "option"
        }
      ],
      "id": "collection",
      "instruction": "Ask for the address and the preferred period. One question at a time.",
      "name": "Collect data"
    },
    {
      "actions": [
        {
          "id": "ok",
          "label": "Visit agreed",
          "goes_to": {
            "id": "completed",
            "result": "Visit booked",
            "kind": "end"
          }
        }
      ],
      "id": "confirmation",
      "instruction": "Repeat the agreed address and period and ask the customer to confirm.",
      "name": "Confirm visit"
    }
  ],
  "ends": [
    {
      "ends_service": false,
      "id": "desistencia",
      "result": "Customer gave up"
    },
    {
      "ends_service": false,
      "id": "completed",
      "result": "Visit booked"
    }
  ],
  "flow": {
    "description": "Books a technical visit at the customer's address.",
    "id": "schedule_visit",
    "name": "Book visit"
  },
  "trigger": {
    "examples": [
      "I wanted to book a visit",
      "can you come here tomorrow?"
    ],
    "not_when": "They only want to know the price or the deadline, without asking for a visit.",
    "when": "The customer wants to book, reschedule or cancel a technical visit."
  },
  "start": "collection",
  "schema_version": 1
}
```

### 8.4 Real example: decision with a combinator and a `def`

Excerpt of the IR of `triage_support.star`:

```json
{
  "decisions": [
    {
      "then": {
        "id": "urgente",
        "kind": "step"
      },
      "id": "classify",
      "condition": {
        "args": [
          {
            "field": "report.affects_now",
            "kind": "equal",
            "value": "yes"
          },
          {
            "name": "problema_grave",
            "kind": "function"
          }
        ],
        "kind": "all_of"
      },
      "otherwise": {
        "id": "normal",
        "kind": "step"
      }
    }
  ],
  "defs": [
    {
      "name": "problema_grave",
      "source": "def serious_problem(data):\n    # Advanced rule: receives the flow data and returns True or False.\n    # It only reads what is in the Case; it has no clock, network, file nor random.\n    summary = data.get(\"report\", {}).get(\"summary\", \"\").lower()\n    for word in [\"stuck\", \"does not open\", \"lost\", \"urgent\"]:\n        if word in summary:\n            return True\n    return len(summary) > 200"
    }
  ]
}
```

Notice two things: (1) `condition` is a tree of combinators with the `function` as a leaf — the future UI edits the tree and ignores the text of the `def`; (2) `defs[].source` keeps the exact text, so that the engine recompiles it and checks the IR.

## 9. Canonical form and round trip

Two different operations, on purpose:

| Operation | Input | Output | Comments |
|---|---|---|---|
| **Format** (`POST /flows/format`, CLI `poph flow format`) | script text | the same script, formatted | **preserved** |
| **Generate** (future UI, from the IR) | IR | script | **lost** (the IR keeps no comment) |

Rules of the canonical form (for the formatter, FX-29):

- Order of the declarations preserved: `flow`, `def` blocks, `step`/`decision` in the order of the file and then the `send_document` components in the order of the file.
- `field`/`action`/`end` with the two (one) first positional arguments; the rest named.
- `True`/`False`, double quotes, 4 spaces of indentation, one blank line between declarations, trailing comma kept in multi-line lists.
- Accents preserved exactly.
- Round trip (A2 of the PRD): `text → IR → text → IR` produces **the same IR**.

## 10. Diagnostics

**Closed** list: every diagnostic has a code; a new code enters here first. Publishing requires **zero errors**; a warning does not block. The message names the problem and suggests what to fix (the exact format of the response is in `api.md`, when the route exists — FX-27).

The list is checked in **three places**, and the point of the diagnostic changes with each one:

| Direction | Input | Where the diagnostic points | Codes |
|---|---|---|---|
| **Compiler** (FX-10) | the script text | **line and column** of the excerpt (`line`/`column`, 1-based) | `FLX01`–`FLX30`, `FLX33`–`FLX35`, `FLX51`–`FLX64`, `FLX66` |
| **Projection and publication** | an IR and the organisation documents | **node path** in the structure | `FLX31`, `FLX32` (and the semantic ones) |
| **Validator** (FX-11) | an **IR** already compiled | **node path** in the structure (`steps[2] (id "delivery") > actions[1] > goes_to`), without line and without column | the semantic ones: `FLX14`–`FLX19`, `FLX21`–`FLX23`, `FLX25`, `FLX27`, `FLX29`, `FLX51`–`FLX55`, `FLX59`–`FLX63`, `FLX65` |

The validator exists for the structure that did **not** go through the compiler now: an imported flow, an old revision, an IR written by hand. See §10.4. The codes that only make sense in the text (`FLX01`–`FLX13`, `FLX20`, `FLX24`, `FLX26`, `FLX28`, `FLX56`–`FLX58`, `FLX64`) are not re-emitted over the IR: there the shape is already guaranteed, and the long-text and trigger ones are writing hints, which the compiler already gave on publication.

### 10.1 Errors (they block the publication)

| Code | When it appears | Message the product prints |
|---|---|---|
| `FLX01` | invalid syntax; the parser points line and column | "Syntax error in the script: line 12, column 5: the `[` list is not closed." |
| `FLX02` | source above 32 KB | "The script has 41984 bytes and the limit is 32768 bytes (32 KB). Move long texts out of the instructions or split the flow in two." |
| `FLX03` | construction outside the dialect: `load`, `while`, `lambda`, `class`, `try`, `import`, `raise`, f-string, `**` | "`load` is not part of the flow language: a flow does not import another file." |
| `FLX04` | limit exceeded on the load (ticks, heap, depth, deadline) | "The script ran too much while loading (ticks, memory, depth or the 1 s deadline). The top of the file must hold only declarations; check whether a `def` has a long loop." |
| `FLX05` | item at the top that is not a declaration; unknown declaration; declaration inside `def` | "There is no assignment at the top of the file (`x = ...`): only `flow(...)`, `step(...)`, `decision(...)` and `def`." |
| `FLX03` (note) | `for` and `if` at the top are refused by the parser (they would not reach `FLX05`), and come out with `FLX03` | "`load` is not part of the flow language: a flow does not import another file." |
| `FLX06` | value with the wrong type in an argument (list, text, boolean) | "`required` of field `collection.cep` must be `True` or `False`, not text." |
| `FLX07` | name that does not exist in the dialect (`open`, `time`, `print`, `getattr`…) | "`time` does not exist in the flow language: the script has no clock, network, file or randomness. Use the flow steps, fields and combinators." |
| `FLX10` | `flow(...)` missing or more than one | "The file does not declare `flow(...)`. One file is one flow: start with `flow(id = ..., name = ..., start = ..., trigger = trigger(...))`." |
| `FLX11` | required argument missing | "`flow` did not receive `start`: give the id of the step where the conversation starts." |
| `FLX12` | unknown argument (catches typing errors) | "`field` does not have argument `obligatorio`. The arguments are: id, label, kind, required, options, help. Check the spelling: a misspelled argument is refused instead of ignored." |
| `FLX13` | id outside the format (2 to 64, `[a-z][a-z0-9_]*`) | "The id `Schedule Visit` is not valid: use lowercase letters, digits and `_`, from 2 to 64 characters, for example `schedule_visit`." |
| `FLX14` | repeated id (step, decision, field in the step, action in the step) | "The id `collection` is declared twice. Every step, decision, field and action has a unique id in its scope." |
| `FLX15` | destination that does not exist in `start`, `goes_to`, `then`, `otherwise` | "Action `collection.confirm` goes to step `confirmation_final`, which does not exist. Use the id of a step or a decision." |
| `FLX16` | the same `end` declared with different arguments | "End `completed` appears with different arguments here and on line 12: use the same `end(...)` in both places." |
| `FLX17` | `requires` cites a field that does not exist in the step | "Action `collection.confirm` requires field `zip`, which does not exist in step `collection`." |
| `FLX18` | problem in the `options`: `option` with fewer than 2, repeated option, `options` in a field that is not `option` | "Field `collection.period` is `option` and needs at least two `options`." |
| `FLX19` | invalid rule or actor: `condition` is not a combinator nor `function`; `function` cites a `def` that does not exist; actor outside `actors` of the step | "Action `collection.confirm` belongs to actor `attendant`, which is not in `actors` of step `collection`. Add `attendant` to `actors` or remove the action `actor`." |
| `FLX20` | unknown field type | "Field `collection.cep` has kind `phone`; use `text`, `number`, `data`, `boolean`, `option` or `attachment`." |
| `FLX21` | malformed combinator: field outside `step.field`, wrong arity (`all_of`/`any_of` < 2, `not_` ≠ 1), unknown combinator | "the rule of decision `classify` uses `equal` without the field and the value: `equal("step.field", "value")`." |
| `FLX22` | combinator cites a step or field that does not exist | "Action `collection.confirm` compares `report.zip`, but step `report` does not have field `zip`." |
| `FLX23` | cycle between decisions (including a decision that points at itself) | "The decisions form a cycle (`a → b → a`): a flow cannot go back to a decision already evaluated." |
| `FLX24` | `def` outside the format: it is not `def name(data)`, uses a reserved name of the dialect (including `send_document` and `document_value`), or repeats the name of another `def` | "`def problem_grave(data, extra)` must receive a single argument called `data`: `def problem_grave(data):`." |
| `FLX25` | variable with an invalid format — including a reserved prefix with a field that does not exist (`{client.name}`, `{case.opened_at}`): only `{case.id}` and `{client.peer}` are valid | "The message uses `{client.name}`, which does not exist. The variables are `{step.field}`, `{case.id}` and `{client.peer}`." |
| `FLX26` | `{...}` in text that does not interpolate (`instruction` of a step or `message` of a component) | "The `instruction` of step `collection` has `{...}`, but an instruction does not interpolate: the agent reads the text as it is. Use a variable only in `message_to_customer`, `notify_whatsapp` and `sync_calendar`." |
| `FLX27` | above 60 nodes (steps + decisions + components + ends) | "The flow has 72 nodes and the limit is 60. Merge similar steps or split the flow." |
| `FLX28` | `notify_whatsapp` with an invalid number | "The number `123` does not work: use digits with the country code, for example `5521999990000`." |
| `FLX29` | malformed `sync_calendar`: operation outside `create`/`update`/`remove`, fixed `start`/`end` outside ISO 8601 with a time zone, `end` that is not after `start` (the validator repeats it over the IR) | "`sync_calendar` does not have operation `delete`: use `create`, `update` or `remove`." |
| `FLX30` | `send_document` without `document` (or with an empty one), or a malformed `send_document`/`document_value` declaration: no source, more than one source, `equals` without `source`, `blank = False`, repeated field key, wrong argument type (for example `values = 42`), unknown or missing argument | "Component `send_proposal` did not receive `document`: choose the id of the document to send (`document = \"<file id>\"`)." |
| `FLX31` | document absent from the organisation, not a PDF or unreadable (depends on the organisation; checked on projection and publication) | "Document `file_proposal` does not exist in this organisation or cannot be read." |
| `FLX32` | document field without a mapping or mapping of a field that no longer exists (depends on the organisation; checked on projection and publication) | "Document `proposal.pdf` has field `Name` (key `name`) without a mapping in component `send_proposal`." |
| `FLX33` | `document_value` origin with an unknown step or field, an invalid `step.field` path, or a field whose step no path visits before the component (not available before this point) | "component `send_proposal` uses `collect.name` as origin for field `name`, but no path visits step `collect` before it: the field is not available before this point." |
| `FLX34` | attachment field as origin, or `equals` used with a source field that is not `option` | "component `send_proposal` uses `collect.document` as origin for field `name`, but an attachment cannot fill a document field." |
| `FLX35` | component as the flow `start`, or a cycle formed only by components and decisions without passing through a step | "The components form a cycle without passing through a step (send_a → send_b → send_a): a flow cannot loop back to a component without going through a step." |

### 10.2 Warnings (they do not block)

| Code | When it appears | Message the product prints |
|---|---|---|
| `FLX51` | step without any action | "Step `confirmation` has no `action(...)`: the conversation does not leave it. Add an action with `goes_to`." |
| `FLX52` | step or decision unreachable from `start` | "Step `confirmation` is not reachable from `start = "collection"`. Check the `goes_to`." |
| `FLX53` | field that no action requires and no rule or document mapping reads | "Field `collection.period` is not required by any action, read by any rule or mapped in a component: nobody uses the value." |
| `FLX54` | `equal`/`different` comparing with a value outside the `options` | "Decision `classify` compares `report.affects_now` with `maybe`, which is not one of the options (yes, no): the test never matches." |
| `FLX55` | condition that always gives the same result (`equal` and `different` of the same field/value in the same conjunction; the same test repeated in a disjunction) | "Decision `classify` cannot be true with `report.affects_now` equal and different from `maybe` at the same time." |
| `FLX56` | trigger without `examples` | "The trigger has no `examples`: with 2 or 3 typical customer lines Jev is more accurate." |
| `FLX57` | trigger without `not_when` | "The trigger has no `not_when`: say in which situation the flow must NOT start." |
| `FLX58` | `notify_whatsapp` without any variable | "`effects` of action `collection.confirm` notifies the team without any variable: it always receives the same text, without knowing which conversation it is about." |
| `FLX59` | step/field variable that does not exist in the flow | "The message uses `{identification.order_number}`, but step `identification` does not have field `order_number`: it comes out empty in the conversation." |
| `FLX60` | `greater`/`less` on a field that is not `number` | "Action `collection.confirm` uses `greater`/`less` with `collection.period`, but the field is `text`: change the kind to `number` or use `equal`." |
| `FLX61` | `def` defined and not used | "Function `serious_problem` is defined and no decision uses `function("serious_problem")`. Call it or delete it." |
| `FLX62` | actor listed in the step without any action of theirs | "Step `triagem` allows `attendant`, but no action belongs to it: in practice it has nothing to do here." |
| `FLX63` | `on_enter` uses a variable of the step itself | "`on_enter` of step `confirmation` uses `{confirmation.received}`, which is only filled inside the step itself: the message comes out with empty text." |
| `FLX64` | text above the recommended length (`when`/`not_when` > 400; `instruction` > 1000) | "The `instruction` of step `collection` has 1240 characters; the recommended maximum is 1000, because it enters the prompt on every turn." |
| `FLX65` | `forward(...)` cites a department the organisation does not have, or a name that matches more than one department | "The forwarding sends the service to department `Logistics`, which does not exist in this organisation: the effect will fail in the conversation. Check the department name." |
| `FLX66` | `document_value` origin is available in a visited step on some path to the component but not required in `requires` by every path: the field may come out blank | "component `send_proposal` uses `collect.name` as origin for field `name`, but some paths reach it without requiring `collect.name` in an action: the field may come out blank." |

`FLX31`, `FLX32` and `FLX65` are born **only** over the IR, on projection and publication: they depend on the documents or departments of the organisation, which the script text does not know. See §4.10, §4.9 and §10.4.

### 10.3 Execution failures (they are not publication diagnostics)

| Code | What happened | Effect |
|---|---|---|
| `FLXR01` | the `def` raised an error (missing key without `.get`, division by zero, unexpected type) | execution `failure`, with the error in the event; the Case stays open |
| `FLXR02` | the `def` returned something that is not `True`/`False` | execution `failure`; never "true by accident" |
| `FLXR03` | rule limit exceeded (ticks, heap, 200 ms deadline) | execution `failure` |
| `FLXR04` | more than 10 decision jumps in the same pass | execution `failure` with the path travelled |
| `FLXR05` | unreadable `data_json` or value of an invalid type written in the execution | execution `failure`; nothing is overwritten |
| `FLXR06` | stored IR diverges from the recompilation of the text (`ir_divergent`) | execution `failure` **closed**: the engine does not guess which of the two is right |

An **effect** failure (message, notification, forwarding) is not an execution failure: it stays `failed`, with attempts and an event in the Case, and the transition keeps applying (PRD L11).

### 10.4 Revalidation of an IR and department resolution

Two pure operations work over the IR, without a database, without network, without clock and without file:

| Operation | What it does | When it runs |
|---|---|---|
| `validate(ir) -> [diagnostic]` | checks repeated ids, destination/start/`requires`, options, actor, combinator and rule field, `function` without `def`, message variable (format, existing field, the step itself), decision cycle, node cap; it warns about a step without an action, unreachable node, unused field, value outside the options, contradictory condition, text comparison, unused `def` and a variable that comes out empty | import, IR of an old revision, checking of a structure written by hand — it is **not** needed for the IR that has just been compiled (the compiler already checked it, in the text) |
| `resolver_departments(ir, departments of org)` | translates each name cited in `forward(...)` into the department id; it returns one resolution per name, with an empty `department_id` when it does not match a single one | publication (writes `flow_revisions.resolutions_json`, FX-09) |

**The point of the diagnostic in the revalidation is the node path**, because there is no text to point line and column:

| Path | Where it is |
|---|---|
| `start` | the `start` field of the flow |
| `flow (id "schedule_visit")` | the whole flow (node cap) |
| `steps[2] (id "delivery")` | the step |
| `steps[2] (id "delivery") > fields[0]` | the field |
| `steps[2] (id "delivery") > actions[1] > goes_to` | the destination of the action |
| `steps[2] (id "delivery") > actions[1] > requires` | the `requires` list |
| `decisions[0] (id "classify") > condition > args[0]` | the condition inside the combinator |
| `steps[1] (id "confirmation") > on_enter[0] > text` | the variable inside the message |
| `ends[1] (id "finished")` | the outcome |
| `defs[0] (name "problem_grave")` | the rule function |

**Order of the diagnostics:** the ones that point at nodes come out in the order of the nodes of the IR (steps, then decisions, then ends); the graph ones (cycle, reach), the cap, and the usage ones (field and `def`) come afterwards. The same IR always produces the same list.

**Another difference in relation to the compiler:** the revalidation compares the **destination to an end** with the declaration in `ends` (`FLX16`) and refuses an end that is not declared (`FLX15`) — in the IR the same `end` appears twice (in the destination and in the list), and the two copies have to say the same thing.

**Department matching:** it ignores leading and trailing spaces and case; **accents count** (an accented letter makes the stored name different from the one written in the script). A name that does not match or that matches more than one department comes out with `FLX65` and without an id: publication writes the empty resolution and the service records the effect as `failed`, with an event in the Case (the transition is not undone, L11).

## 11. The example flows

| File | What it teaches |
|---|---|
| [`tests/flows/examples/schedule_visit.star`](../../tests/flows/examples/schedule_visit.star) | the minimal shape: header, trigger, two steps, two ends |
| [`tests/flows/examples/triage_support.star`](../../tests/flows/examples/triage_support.star) | decision in both forms: combinator (`all_of`/`equal`) and `def`; three ends |
| [`tests/flows/examples/confirm_delivery.star`](../../tests/flows/examples/confirm_delivery.star) | effects: message to the customer with a variable, `notify_whatsapp` to the team with `{case.id}`, `forward` to another department and an end that closes the service |
| [`tests/flows/examples/send_document.star`](../../tests/flows/examples/send_document.star) | component `send_document` with `document_value` mappings (`source`, `equals`, `fixed`, `fixed_mark`, `blank`) and a component destination from an action |

The examples are loaded by the validator and end with no diagnostic at all; the IR of each one is generated by `poph flow ir`.

> **Language of the examples.** The example scripts shown in this document use the labels and sentences this
> document uses. The files published under `tests/flows/examples/` are golden test inputs; the IR samples above
> mirror this document, not the bytes of those files.

The **46 compiler diagnostics** (`FLX01`–`FLX30`, `FLX33`–`FLX35`, `FLX51`–`FLX64`, `FLX66`) each have a mutated case that triggers them, in the test folder of the crate; `FLX65` has a case over the IR (§10.4). `FLX31` and `FLX32` depend on the organisation and belong to projection and publication. The execution failures (`FLXR01`–`FLXR06`) belong to the engine (FX-13 onwards) and are not covered by those validators.

## 12. What changes in relation to POP Atende

| Before (POP Atende) | Now (Harness) | Practical effect |
|---|---|---|
| Flow of the agent / org template with association | Flow of the **org**, permission per agent | changing the agent does not lose the flow; releasing or denying is a list |
| A Case is only born with the flow | A Case is born with the **conversation** | every service has a record; the flow is a sub-item |
| `next_step: "closed"` closes the Case; state `closing_pending` | `end(...)` concludes only the **execution**; closing is explicit (`ends_service = True`) | the customer may have several flows in the same service |
| Several active Cases per conversation (up to 3 in the prompt) | **one active execution** per Case | smaller prompt, without ambiguity |
| `completion` `auto`/`any`/`all` | only the automatic behaviour (the only one actually used) | fewer options, same effect as the canonical one |
| Actors `client`, `provider`, `operator`, `system` | `agent` and `attendant` (and `system` only as an event actor) | the customer is never an actor; an external provider is out |
| Automatic transition by breadth-first search, executing intermediate actions | **removed**: error with the valid actions | the agent only advances what it asked for |
| Conditional in `pop_expr` (text) or a simple rule | declarative combinators **or** `def` | the UI edits the declarative part; the advanced one stays as code |
| Notification and forwarding as "satellite" nodes linked by edges | **effects** inside the action or the `on_enter` | it becomes clear what each action fires |
| A variable that does not exist becomes empty, without a warning | empty **and** a warning on publication (`FLX59`) | fewer crooked messages reaching the customer |
| Initial step marked by `is_entry` | `start = "id"` in `flow(...)` | there is no way to forget to mark the entry |
| Free expression in `def` with access to product helpers | pure `def`, one `data` argument, without clock/network/file/random | deterministic and testable rule |
| Executor/assignment, calendar, PDF, providers | **out** | smaller scope; they come back through their own specification |

## 13. Contract open points (for the maintainer to decide)

These are choices that this document closes one way, but that belong to the owner of the contract. If any of them changes, the IR and the compiler change before FX-10; none blocks FX-04.

| # | Subject | What I adopted | Why / what changes if it is something else |
|---|---|---|---|
| P1 | Where `start` and `trigger` sit in the IR | **hoisted**: in the script they are arguments of `flow(...)`; in the IR they become top-level keys (`start`, `trigger`) | it follows D4 and keeps the example of PRD §5.1 valid. If you prefer everything inside `flow{}`, the schema and the compiler change |
| P2 | Names of the actors in the IR | `steps[].action_actors` and `actions[].actor` | it avoids the ambiguous "actor" field of D5; the event actor does not enter the IR |
| P3 | Order and shape of `ends[]` | order of the first appearance; without `kind` inside the array (the discriminant only exists inside `goes_to`) | it leaves `ends[]` as a catalogue, not as a destination |
| P4 | How a decision uses a `def` | `function("name")`, with the `def` outside the rule | the direct call `problem_grave(data)` does not exist on the load (there is no data); `function` is serialisable in JSON |
| P5 | `otherwise` mandatory in the decision | **yes**, always | a decision without `otherwise` leaves the service without a destination; the engine does not invent one |
| P6 | Cycle between decisions | **publication error** (`FLX23`), stricter than PRD §6.4 (which treats it as an execution failure) | it catches the mistake before a customer reaches it; the failure `FLXR04` remains for the chaining above 10 |
| P7 | Text comparison | `equal` exact (it only removes leading/trailing spaces, distinguishes case); `contains` ignores case **and** accents | `contains` is for customer speech; `equal` is for an option value. If you want everything insensitive, the semantics and the engine change |
| P8 | Minimum id of 2 characters | **2 to 64** (`ok` is a valid id) | 3 would bar natural names like `ok`, `go`, `yes` |
| P9 | Interpolation only in messages | `{...}` only in `message_to_customer` and `notify_whatsapp`; in the other texts it is an **error** (`FLX26`) | the agent reads `instruction` as text; interpolating there would give the impression that the prompt is assembled by variable |
| P10 | Form of the call | `message_to_customer`/`forward` with the positional text; `notify_whatsapp` with named `to`/`message` | it follows the example of the PRD; if you prefer everything named, it is only the compiler accepting both forms when reading |
| P11 | `end.result` | free text, written in the execution | if it becomes a closed enum (for metrics), it needs a list of results per flow |
| P12 | `field.help` | new argument, no effect in the service | it is a hint for the future UI; if you do not want a new field in the IR, it leaves now (before publishing) |
| P13 | Comments | the formatter preserves them, generating from the IR loses them | the IR is structure, it keeps no comment; documented so that the author is not surprised |
| P14 | Maximum source | 32 KB (D1) | PRD §9 still carries `65536` in `max_source_bytes`; the PRD needs to change to 32,768 |
| P15 | Variables in the closed list | only `{step.field}`, `{case.id}`, `{client.peer}` | if the operation asks for one, e.g. `{case.opened_at}`, it enters as a new field (additive change) |

### 13.1 Closed in the implementation

Points that the implementation had to decide and that the maintainer accepted; they stay here so that the script author and the future UI do not trip over them:

| # | Subject | Decision | Where it appears |
|---|---|---|---|
| I1 | Argument value | **literal only** (text, number, boolean, `None`, list of literals or declaration call); a calculated expression gives `FLX06` | §4 |
| I2 | Form of the call | a single one per declaration, the one of the document: `field`/`action`/`end`/`message_to_customer`/`forward`/combinators by position; `flow`/`step`/`decision`/`trigger`/`notify_whatsapp` named. The other form gives `FLX12` | §4 |
| I3 | `for`/`if` at the top | refused by the parser and come out as `FLX03` (not as `FLX05`) | §10.1 |
| I4 | Assignment at the top | the parser lets it through; whoever refuses it is the compiler, with `FLX05` | §10.1 |
| I5 | Two `def`s with the same name | `FLX24` (the parser would only crash at load time) | §10.1 |
| I6 | Reserved variable prefix | `{case.*}` and `{client.*}` outside `case.id`/`client.peer` give `FLX25`, not `FLX59` | §10.1 |
| I7 | IR defaults | optional text comes out as `null` (not as `""`); lists `[]`; booleans `false`; `action_actors` `["agent"]` | §8.2 |
| I8 | Order in the IR | `steps`/`decisions`/`defs` in the order of the script, `ends` in the order of the first appearance, fields in the order of the schema; the IR uses no map | §8.2 |
| I9 | Equality of `load` | compare the **canonical JSON** of the stored IR with the one of the recompilation: formatting does not count, value and order do | §8.2 |
| I10 | Divergence error | `DomainError::IrDivergent` in `poph-types` (`ir_divergent`, HTTP 409); the engine fails closed (`FLXR06`) | §10.3 |
| I11 | `FLX04` in practice | it only fires if the load exceeds a limit — with the valid shape, the top of the file executes nothing, so it is the safety net, not the common path | §3.4 |
| I12 | `FLX65` | first free code in the warning range: it is a **warning**, not an error, and it is only born over the IR | §10.2, §10.4 |
| I13 | Department matching | leading and trailing spaces and case do not count; accents count | §4.9, §10.4 |
| I14 | Scope of the revalidation | `validate(ir)` also covers `FLX16` (divergent end), `FLX19` (`function` without `def`, actor outside the step), `FLX21` (shape of the field in the rule), `FLX25`/`FLX59`/`FLX63` (message variable) and `FLX51` (step without an action), besides the graph, usage and cap codes: without that, an IR from outside would pass with a broken flow and a message coming out empty | §10.4 |
| I15 | Path of the evaluation | combinators in **native Rust** (IR, microseconds, without allocating a script value) and **only** `function("name")` in Starlark: it is decision D2, now implemented (`poph_flows::rules`) | §6 |
| I16 | Non-preemptive deadline | the `def` and the script load run in their **own thread**, with the deadline plus a **25 ms** margin; if it is exceeded, `rule_limit` at once and the abandoned thread ends on its own. Without that, `"x" * 1000000000` inside a `def` would stall the turn for seconds | §6.3 |
| I17 | Depth of the rule | the evaluation stops at **32 levels** of nesting with `invalid_rule`, instead of blowing the native stack — only reachable with an IR written by hand | §6.1 |
| I18 | Number × text | text that is a number compares as a number; a non-numeric value gives **false** (warning `FLX60` on publication); a literal that is not a number is an **error** `invalid_rule` | §6.2 |
| I19 | Error codes | `invalid_rule` and `rule_limit` in `poph-types`, HTTP **400** (a defect of the published flow or the cost of the rule — fixing it is republishing, it is not the customer's request that is wrong); neither brings a process or turn down | §6.4 |
| I20 | Rule limits | ticks **10,000**, heap **1 MiB**, stack **128**, deadline **200 ms** — tighter than the load ones (1 s), because the rule runs on every decision of the service | §3.4, §6.3 |

### 13.2 What the PRD needs to change (warn the maintainer, do not edit the PRD)

1. §9: `flows.max_source_bytes` becomes **32768** (it was 65536), to match the maintainer's decision and §3.4 of this document.
2. §5: `while` and `**` do not exist in Starlark; the abuse example is `"x" * 1000000000` (the FX-01 spike already recorded that).
3. §5: the latency target per rule may drop from 200 µs to **20 µs p95** (measured 1.7 µs); the RAM one stays at **92.8 kB** per flow of 40 nodes.
4. §6.4: a cycle between decisions becomes a **publication error** (`FLX23`), not an execution failure.
5. §6.6-3: the warning list of the PRD is covered by `FLX51`–`FLX64`; none was left out.
6. §6.8: the message variables now apply only in `message_to_customer` and `notify_whatsapp` (`FLX26` in the other texts).
7. §7.3: the route names are closed in **FX-27** (the text says FX-25). The same error was already pointed out by the maintainer.

## 14. Status and what has not been tested

This is the final version of the language. The notes of each implementation step stayed in the history of the
repository; what was done and tested is in [`flows-and-cases.md`](../concepts/flows-and-cases.md).

**Implemented and tested:**

- **Compiler (FX-10):** `poph_flows::compile` builds the IR and emits the diagnostics with line and column. The
  three examples compile to the golden IR in `tests/flows/ir/`. `poph_flows::load` refuses an IR that does not
  match the text (`ir_divergent`). Tests: `crates/poph-flows/tests/compiler.rs`.
- **Validator (FX-11):** `poph_flows::validate` revalidates an IR that did not come from the compiler, pointing at
  the node path; `resolver_departments` translates name into id (`FLX65`). Tests: `tests/validator.rs`.
- **Rules (FX-12):** combinators in native Rust and `def` in the frozen module, with a deadline. Tests:
  `tests/rules.rs` (one case per combinator and per error outcome, including `"x" * 1000000000`, recursion and
  loop).
- **Canonical form and diff (FX-16, FX-17):** `tests/formatter.rs`, `tests/diff.rs`.
- **Engine, effects and API:** described and proven in [`flows-and-cases.md`](../concepts/flows-and-cases.md), with the tests cited in each section.

**Not tested, or pending:**

- A `def` that tries to change the data dictionary. It receives a copy, but there is no specific test for that.
- IR version against a previous case. There is no IR of a previous version; the additive rule is only tested with
  an unknown field being ignored on the read.
- Revalidation of the diagnostics `FLX13` (id format), `FLX20` (field type), `FLX24` (shape of `def`), `FLX64`
  (long text) and of the `notify_whatsapp` check in the validator: they were marked as not checked in FX-11,
  and I did not recheck them in this revision.
- G9 with the real Jev: the quality of the choice and the cost in tokens depend on FX-37, which awaits
  authorisation.
- Compilation for ARM64 (check on VM3), which requires authorisation.
