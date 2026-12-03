# POP Harness flow language (backend)

> **English copy.** Text the product prints (UI labels, CLI output, log lines, error messages and prompts) is
> shown here in English translation; identifiers, commands, routes, configuration keys, metrics and test names
> are kept literally as published. The classes of retained Portuguese are listed in `AUDIT_REPORT.md`.

Version 1.0 · 21/11/2026 · task **FX-02** · internal specification of the Flows and Cases module
Status: **specification of the dialect**, of the IR schema and of the diagnostic list. The implementation follows this document.

This document is the reference of the language: the dialect, the compiled structure (IR) and the diagnostics. Final version (FX-38). The module is implemented; what was done and tested is in [`FLOWS.md`](FLOWS.md). It describes **only the backend**: the Console UI does not change.

## 0. On one page

1. **One file = one flow**, written in Starlark (a subset of Python), with declarations at file level: `fluxo(...)`, `etapa(...)` and `decisao(...)`. `def` only for pure rules.
2. **The script describes; the engine executes.** Nothing "waits for the customer's answer" inside the script: the state (current step, filled fields, history) stays in the database (`fluxo_execucoes`, `fluxo_execucao_etapas`) and the engine reads the IR to decide the next step.
3. **Two evaluations, with different limits:** the *load* (once, when publishing or opening the revision) collects the declarations and builds the IR; the *rule* (on every decision) evaluates only combinators in native Rust or one `def` in Starlark, with a short deadline.
4. **The IR is the compiled structure in JSON** (`schema_versao = 1`), kept next to the text in the revision. The IR never stays in memory as JSON: the engine deserialises it into structs and recompiles the `def`s.
5. **Every configuration has a written effect** in the "you configure → what happens in the service" table of each declaration (§4).
6. **Every error has a code, line, column and suggestion in Portuguese** (§10). Publishing only happens without any error; warnings do not block.
7. The three complete example flows are in [`tests/fluxos/exemplos/`](../tests/fluxos/exemplos/) and are validated on every run (§11).

## 1. Scope and relation to the rest of the module

**Inside this document:** the dialect, the meaning of each declaration, the data types of an execution, the rules and combinators, the message variables, the IR schema, the shape diagnostics (with what blocks the publication) and the planned differences in relation to POP Atende.

**Outside (each one in its own task):** how the Jev chooses the flow (G9, FX-22), the step advance and effect engine (FX-11 to FX-21), the routes (FX-27), the tables (FX-05/06), the diff between revisions in Portuguese (FX-28), the formatter (FX-29) and the editing UI (future specification).

**Maintainer decisions that this document obeys** (21/11/2026):

| # | Decision |
|---|---|
| D1 | Limits: source ≤ **32 KB** (refused before compiling); heap **64 MB**, ticks **5,000,000** and depth **128** on the load; deadline **1 s** to compile and **200 ms** to evaluate a rule. `while` and `**` do not exist in Starlark: the abuse example is `"x" * 1000000000`. |
| D2 | The combinators (`igual`, `e`, …) are declarative IR evaluated in native Rust, **without** going through Starlark. Only the `def`s run in Starlark, at runtime. |
| D3 | Globals: the list is closed and **does not include** `fail`, `getattr`, `hasattr`, `dir` nor `type`. There is no clock, network, file nor random. |
| D4 | IR: `schema_versao = 1`, top level with `fluxo{id,nome,descricao}`, `gatilho{quando,nao_quando,exemplos}`, `inicio`, `etapas[]`, `decisoes[]`, `fins[]` and `defs[{nome,fonte}]`; ids in text; rules serialisable in JSON; future change only **additive**. |
| D5 | Two separate actor types: **action actor** (`agente` \| `atendente`) and **event actor** (`agente` \| `atendente` \| `sistema` \| `jev` \| `admin`). The IR has no single ambiguous "actor" field. |
| D6 | The end of a flow **does not** close the Case; it only closes with `fim(encerra_atendimento=True)`, whose default is `False`. The G8 (farewell to the customer) does not close the service. |
| D7 | Numbers measured in FX-01 enter the document: **92.8 kB** of RAM per flow of 40 nodes, **p95 of 1.7 µs** per rule, **+5.03 MiB** of binary. |

**Measured numbers** (measured in the FX-01 prototype): 92.8 kB per flow of 40 nodes (frozen module + IR in text); p95 of 1.7 µs to evaluate an already loaded rule; +5.03 MiB of release binary. With the cap of 60 nodes (`fluxos.max_nos`), the estimate per flow is around **140 kB**; the RAM target of the loaded revisions remains the one of the PRD (§9, `cache_revisoes_mb = 16`).

## 2. How the script is used

The use case asks for two opposite things: **follow the flow exactly** and **last for days** (the customer disappears and comes back). That is why the script is **declarative**: it describes steps, fields, actions, decisions and ends; the database is what keeps the state.

```
script (.star)  ──compile──►  IR (JSON, schema_versao 1)  ──deserialise──►  engine structs
      │                              │                                              │
      └── published revision ────────┘                     execution (database) ◄───┘
                                                            current step + data + history
```

- **On publication** (`POST /flows/{id}/publish`) and on every opening of a revision, the engine compiles the text, checks that the generated IR is **equal** to the stored IR (`ir_divergente` if it is not) and only then uses it.
- **During the service**, each action of the agent or of the attendant becomes a write in the database; each decision evaluates a rule; each step change writes data and an event.
- **The script is never executed "in the middle" of the conversation**: there is no `esperar_resposta()`, no wait loop and no state in memory. That is why a server crash does not lose the flow.

## 3. The dialect

### 3.1 What a flow file is

- Extension convention `.star`, UTF-8, up to **32 KB** (32,768 bytes). Above that the file is refused before any compilation (`FLX02`).
- **One file, one flow.** `fluxo(...)` appears exactly once (`FLX10`).
- **At file level there are only declarations:** calls to `fluxo`, `etapa` and `decisao`, plus the rule `def`s. Any other item — assignment (`x = ...`), `for`, `if`, `class`, `import`, loose expression (`x = "a"` or `1 + 1`), loose comment outside `#` — is refused (`FLX05`).
- **Free text with accents; identifier without accents.** `id` is `[a-z][a-z0-9_]*`, from 2 to 64 characters (`FLX13`). Labels, instructions, messages and descriptions accept accents and punctuation.

### 3.2 Allowed and forbidden

| Construction | Situation | Why |
|---|---|---|
| Declaration call at the top (`fluxo`, `etapa`, `decisao`) | **allowed** | it is the shape of the flow |
| `def nome(dados):` | **allowed**, only for a pure rule, with one argument called `dados` | advanced rule that the combinator does not express |
| `if`, `for`, `return`, `and`, `or`, `not`, `in`, `len`, `.get(...)`, comparison, arithmetic | **allowed inside `def`** | rule body |
| `load(...)` | **forbidden** | it would import code from outside the flow |
| `while` | **does not exist in Starlark** | an infinite loop would be the obvious form of abuse |
| `**` (exponent) | **does not exist in Starlark** | same |
| `lambda`, `class`, `try`/`except`, `raise`, `import` | **forbidden** | they have no place in a declarative flow |
| f-string (`f"..."`) | **forbidden** | the flow interpolation is `{etapa.campo}` (§7); two syntaxes would confuse the author |
| Recursion (direct or indirect) | **forbidden** | the depth limit (128) turns it into an error, not an infinite loop |
| `print`, `open`, `time`, `random`, `os`, `socket`, `eval`, `exec`, `compile`, `getattr`, `hasattr`, `dir`, `type`, `fail` | **nonexistent** | `FLX07`; there is no clock, network, file, random nor introspection |
| `struct`, `record`, `enum`, `set`, `json`, `breakpoint` | **nonexistent** | unnecessary surface to describe a flow |

### 3.3 The closed list of names the author reaches

Every name a script may use, and nothing beyond that. The compiler registers **exactly** this list in the script environment; a test of FX-10 fails if the list changes without this table changing with it.

| Category | Names | What it is for |
|---|---|---|
| Declarations | `fluxo`, `etapa`, `decisao` | structure of the flow |
| Declaration values | `gatilho`, `campo`, `acao`, `fim`, `funcao` | parts of a declaration |
| Effects | `mensagem_ao_cliente`, `notificar_whatsapp`, `encaminhar`, `sincronizar_agenda` | what happens outside the flow |
| Combinators | `igual`, `diferente`, `maior`, `menor`, `contem`, `vazio`, `e`, `ou`, `nao` | declarative rule |
| Constants | `True`, `False`, `None` | values |
| Pure functions (only inside `def`) | `abs`, `all`, `any`, `bool`, `dict`, `enumerate`, `float`, `int`, `len`, `list`, `max`, `min`, `range`, `reversed`, `sorted`, `str`, `tuple`, `zip` | rule calculation |

**There is no clock, network, file nor random.** The script is deterministic: the same text produces the same IR, always (proven in FX-01: two runs and two threads with the same result).

### 3.4 Limits

| Limit | Value | Where it applies | Configuration |
|---|---|---|---|
| Source size | 32,768 bytes | before compiling | `fluxos.max_fonte_bytes` (fixed at 32 KB in this version) |
| Load heap | 64 MB | compile/publish | internal |
| Load ticks | 5,000,000 | compile/publish | internal |
| Call depth | 128 | load and rule | internal |
| Load deadline | 1 s | compile/publish | internal |
| Ticks of a rule | 10,000 | evaluate `def` | `fluxos.max_ticks_regra` |
| Heap of a rule | 1 MiB | evaluate `def` | `fluxos.max_heap_regra` |
| Deadline of a rule | 200 ms | evaluate `def` | internal |
| Chained decision jumps | 10 | execute | `fluxos.max_saltos_decisao` |
| Nodes per flow (steps + decisions + ends) | 60 | publish | `fluxos.max_nos` |
| Data of an execution | 64 KB | execute | `fluxos.max_dados_bytes` |
| Flows released per agent | 20 | permission/G9 | fixed in this version |

**Known Starlark trap (measured in FX-01):** the heap limit is checked *after* the allocation. A single huge allocation (`"x" * 1000000000`) reaches ~2 GB of RSS and what cuts it is the deadline, not the heap; loops (concatenation, list, recursion) are contained in tens of ms and tens of MB. That is why the requirement is that the deadline be short and that the compilation on publication run in a worker with `RLIMIT_AS` (PRD §11; the design is FX-10's).

### 3.5 A valid example and an invalid example (dialect)

Valid — the smallest possible flow file:

```python
fluxo(
    id = "triagem_rapida",
    nome = "Quick triage",
    inicio = "abertura",
    gatilho = gatilho(
        quando = "The customer wants to speak to a person.",
        nao_quando = "The customer accepts being served by the agent.",
        exemplos = ["I want to talk to an attendant"],
    ),
)

etapa(
    id = "abertura",
    nome = "Abertura",
    acoes = [acao("encaminhar", "Speak to a person", vai_para = "humano")],
)

etapa(
    nome = "Waiting for the attendant",
    nome = "Aguardando o atendente",
    atores = ["atendente"],
    acoes = [acao("atendido", "Served", ator = "atendente", vai_para = fim("concluido"))],
)
```

Invalid — `while` does not exist, `load` is forbidden and assignment at the top is not a declaration:

```python
contador = 0                      # FLX05: only declarations are allowed at the top level
load("outro.star", "ajuda")       # FLX03: `load` is forbidden in the dialect
def gira(dados):
    while True:                   # FLX03: `while` does not exist
        pass
```

## 4. The declarations

Conventions of this section: **positional** = argument without a name, in the order shown; **named** = `chave = valor`. Only the listed arguments exist: any other gives `FLX12` (that is how a mistyped `obrigatorioo` appears at once, and not in silence).

**The value of an argument is always a literal** — text in quotes, number, `True`/`False`/`None`, list of literals, or a declaration call (`campo(...)`, `acao(...)`, `fim(...)`, `gatilho(...)`, a combinator). A calculated expression (`"a" + "b"`, `"x" * 3`, f-string, indexing) gives `FLX06`: calculate the value before writing the flow. Calculation exists only inside `def`.

Each declaration accepts **one** form of call, the one of the examples: `campo`, `acao`, `fim`, `mensagem_ao_cliente`, `encaminhar` and the combinators receive the first arguments by position; `fluxo`, `etapa`, `decisao`, `gatilho` and `notificar_whatsapp` are all named; `sincronizar_agenda` receives the operation by position and the rest by name. The other form is `FLX12`.

### 4.1 `fluxo(...)` — the header of the flow

```python
fluxo(
    id = "agendar_visita",
    nome = "Agendar visita",
    descricao = "Books a technical visit at the customer's address.",
    inicio = "coleta",
    gatilho = gatilho(...),
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` | text (id) | yes | — | identifies the flow in the organisation; it becomes the `slug` and appears in the name of the tools and in the API. It does not change after being published (swapping the `id` creates another flow) |
| `nome` | text | yes | — | readable name, shown to the attendant and in the G9 catalogue |
| `descricao` | text | no | empty | one sentence for the catalogue; it does not go to the customer |
| `inicio` | text (step id) | yes | — | the step in which the execution starts |
| `gatilho` | `gatilho(...)` | yes | — | the text the Jev uses to decide whether the flow starts (§4.2) |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the key of the flow in the org; the agent only uses the flow after it is released, and the `id` is what the permission and the G9 carry |
| `nome` | it appears in the Jev catalogue, in the prompt block and in the Console |
| `descricao` | it appears in the catalogue and in the lists; it is never sent to the customer |
| `inicio` | it defines the first step; without it the file does not publish |
| `gatilho` | it is the only text the Jev reads to decide to start; without it the flow does not enter the G9 |

Valid: the example above. Invalid:

```python
fluxo(
    id = "Agendar Visita",          # FLX13: id with a space and an uppercase letter
    nome = "Agendar visita",
    # missing `inicio`             # FLX11: required argument missing
    gatilho = gatilho(...),
)
```

### 4.2 `gatilho(...)` — when the flow should start

```python
gatilho(
    quando = "The customer wants to book, reschedule or cancel a technical visit.",
    nao_quando = "They only want to know the price or the deadline, without asking for a visit.",
    exemplos = ["I wanted to book a visit", "can you come here tomorrow?"],
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `quando` | text ≤ 400 characters (recommended) | yes | — | positive criterion of the G9: the situation in which the flow serves |
| `nao_quando` | text ≤ 400 | no (warning `FLX57` if missing) | empty | negative criterion; it prevents the flow from capturing a similar but wrong conversation |
| `exemplos` | list of 1 to 5 texts | no (warning `FLX56` if missing) | `[]` | 2 or 3 typical lines of the customer; it improves the Jev's choice |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `quando` | it enters the G9 options as a criterion; it is what the Jev compares with the conversation |
| `nao_quando` | same, as an exclusion criterion |
| `exemplos` | they enter the same G9 criterion, as speech samples |
| (any field) | without a flow released to the agent or with the engine off, none of this is read: the G9 does not ask |

This text **is not sent to the customer** and **does not interpolate a variable** (`FLX26`).

Valid: the example above. Invalid:

```python
gatilho(
    quandoo = "O cliente quer agendar.",   # FLX12: argumento desconhecido
)                                          # FLX11: `quando` missing; FLX56 and FLX57 are warnings
```

### 4.3 `etapa(...)` — one step of the service

```python
etapa(
    id = "coleta",
    nome = "Coletar dados",
    instrucao = "Ask for the address and the preferred period. One question at a time.",
    atores = ["agente"],
    campos = [campo("endereco", "Full address", obrigatorio = True)],
I will note down some details for the visit.],
    acoes = [acao("confirmar", "Dados completos", exige = ["endereco"], vai_para = "confirmacao")],
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` | text (id) | yes | — | identifies the step in the flow (and in the variables `{etapa.campo}`) |
| `nome` | text | yes | — | short name that the agent and the attendant see |
| `instrucao` | text ≤ 1000 (recommended) | no | empty | what the agent should do in this step; it enters the volatile block of the prompt |
| `atores` | list of `"agente"` \| `"atendente"` | no | `["agente"]` | **who may execute an action** in this step |
| `campos` | list of `campo(...)` | no | `[]` | data the step collects |
| `acoes` | list of `acao(...)` | no (warning `FLX51` if empty) | `[]` | the exits of the step |
| `ao_entrar` | list of effects | no | `[]` | what fires on entering the step, before any of its fields is filled |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the value that appears in `{etapa.campo}` and where `vai_para`/`entao`/`senao` point |
| `nome` | it appears in the prompt and in the Case history; the customer does not see it |
| `instrucao` | it guides the agent in the step; it is a volatile part of the prompt (it does not enter the stable prefix, so as not to break the cache) |
| `atores` | it defines who manages to act; an action of an actor not listed is refused in the validation (`FLX19`) |
| `campos` | each field becomes something to ask; only a value of the right type is accepted (§5) |
| `acoes` | they are the only exits of the step; asking for a nonexistent action returns an error with the list of valid actions |
| `ao_entrar` | it fires **on entering** the step — the message leaves even before the step is filled; a variable of the step itself here comes out empty (warning `FLX63`) |

Valid: the example above. Invalid:

```python
etapa(
    id = "coleta",                        # FLX13 if the id has an uppercase letter or a space
    # falta `nome`                        # FLX11
    atores = ["cliente"],                 # FLX19: cliente is not an actor; use agente or atendente
    campos = [campo("cep", "CEP", tipo = "opcao")],   # FLX18: opcao without options
    acoes = [acao("concluir", "Concluir", exige = ["endereco"], vai_para = "fim_x")],  # FLX17 and FLX15
)
```

### 4.4 `campo(...)` — a datum the step collects

```python
campo("endereco", "Full address", tipo = "texto", obrigatorio = True)
campo("periodo", "Period", tipo = "opcao", opcoes = ["morning", "afternoon"])
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` (positional) | text (id) | yes | — | name of the field inside the step; it is the second piece of `{etapa.campo}` |
| `rotulo` (positional) | text | yes | — | what the agent uses to ask and the attendant sees |
| `tipo` | `texto` \| `numero` \| `data` \| `booleano` \| `opcao` \| `anexo` | no | `texto` | validates the value the agent records (§5) |
| `obrigatorio` | boolean | no | `False` | marks the field as necessary for the step to be complete |
| `opcoes` | list of texts (2+) | only when `tipo = "opcao"` | `[]` | the accepted values; any other is refused |
| `ajuda` | text | no | empty | hint for whoever edits the flow (future UI); the engine ignores it |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the key of the value in `dados` and in the message variables |
| `rotulo` | it becomes the agent's question; the customer sees what the agent writes, not the raw label |
| `tipo` | a value outside the type is **refused with the list of errors** (nothing is written halfway) |
| `obrigatorio` | it appears in the field check; an action that `exige` the field only passes with it filled |
| `opcoes` | the agent only accepts one of the values; `igual(...)` against a value outside the list becomes a warning (`FLX54`) |
| `ajuda` | no effect in the service |

Valid: the two examples above. Invalid:

```python
campo("cep", "CEP")                                   # valid: text type, optional
campo("cep", "CEP", tipo = "telefone")                # FLX20: tipo desconhecido
campo("turno", "Turno", tipo = "opcao")               # FLX18: opcao needs 2 options or more
campo("turno", "Turno", tipo = "opcao", opcoes = ["morning", "morning"])   # FLX18: repeated option
campo("nome", "Nome", obrigatorio = "sim")            # FLX06: `obrigatorio` is a boolean
campo("nome", "Nome", obrigatorioo = True)            # FLX12: unknown argument
```

### 4.5 `acao(...)` — an exit of the step

```python
acao(
    "confirmar",
    "Dados completos",
    exige = ["endereco", "periodo"],
    vai_para = "confirmacao",
    ator = "agente",
    efeitos = [notificar_whatsapp(para = "5521999990000", mensagem = "Order {coleta.endereco}")],
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` (positional) | text (id) | yes | — | name of the action in the step; it is what the agent calls in `fluxo_executar_acao` |
| `rotulo` (positional) | text | yes | — | readable description, used by the agent and by the attendant |
| `vai_para` | step id, decision id or `fim(...)` | yes | — | where the execution goes when the action is executed |
| `exige` | list of field ids **of the step itself** | no | `[]` | fields that need to be filled for the action to be valid |
| `ator` | `"agente"` \| `"atendente"` | no | empty = any actor of `atores` | restricts who may execute this action |
| `efeitos` | list of effects (§4.9) | no | `[]` | fires a message, notice or forwarding together with the action |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id` | it is the name the model has to use; an invented name returns an error with the list of valid actions (there is no hidden transition) |
| `rotulo` | it appears in the list of actions the agent receives in the prompt |
| `vai_para` | the execution changes step/decision in the same write; `fim(...)` concludes the execution |
| `exige` | with a missing field, the action is refused and the answer says **exactly which ones are missing** |
| `ator` | an action restricted to the attendant cannot be executed by the agent, and vice versa |
| `efeitos` | they are fired **after** the transition is accepted; an effect failure does not undo the transition and becomes an event |

Valid: the example above. Invalid:

```python
acao("confirmar", "Dados completos")                          # FLX11: `vai_para` missing
acao("confirmar", "Dados completos", vai_para = "coleta_x")   # FLX15: step that does not exist
acao("confirmar", "Dados completos", vai_para = "confirmacao", exige = ["cep"])   # FLX17: field does not exist in the step
acao("confirmar", "Dados completos", vai_para = "confirmacao", ator = "cliente")  # FLX19: invalid actor
acao("confirmar", "Dados completos", vai_para = "confirmacao", efeitos = [enviar_email("x")])  # FLX05: unknown effect
```

### 4.6 `decisao(...)` — a fork

```python
decisao(
    id = "tipo_de_periodo",
    se = igual("coleta.periodo", "morning"),
    entao = "visita_manha",
    senao = "visita_tarde",
)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` | text (id) | yes | — | name of the decision; it is a valid destination of `vai_para` and of another branch |
| `se` | combinator or `funcao("nome")` | yes | — | the rule evaluated with the data of the moment |
| `entao` | step id, decision id or `fim(...)` | yes | — | destination when the rule is true |
| `senao` | step id, decision id or `fim(...)` | yes | — | destination when it is false |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `se` | it is evaluated on every pass, **with the data already recorded**; it keeps no result |
| `entao` / `senao` | the engine follows the branch in the same transaction and writes the event `decisao_resolvida` with the result |
| (chaining) | a decision that leads to another decision is followed up to **10 jumps**; above that the execution fails (`FLXR04`); a cycle between decisions is refused on publication (`FLX23`) |
| (going back to a step) | a decision may go back to a step already visited — the history per step keeps each visit |

Valid: the example above. Invalid:

```python
decisao(id = "classificar", se = "afeta_agora == sim", entao = "urgente", senao = "normal")   # FLX19: `se` is not a combinator nor `funcao(...)`
decisao(id = "classificar", se = igual("relato.cep", "1"), entao = "urgente", senao = "normal")  # FLX22: field does not exist
decisao(id = "classificar", se = funcao("urgente"), entao = "urgente", senao = "normal")        # FLX19: `def` does not exist
decisao(id = "classificar", se = e(igual("relato.afeta_agora", "sim")), entao = "urgente", senao = "normal")  # FLX21: `e` with 1 argument
decisao(id = "a", se = funcao("grave"), entao = "b", senao = "b")   # valid
decisao(id = "b", se = funcao("grave"), entao = "a", senao = "normal")   # FLX23: cycle a → b → a
```

### 4.7 `fim(...)` — the closing of the execution

`fim(...)` is not a top-level declaration: it is a **value** used in `vai_para`, `entao` or `senao`. Every end used in the file appears in `fins[]` in the IR, in the order of the first appearance.

```python
fim("concluido", resultado = "Visit booked")
fim("concluido", resultado = "Visit booked", encerra_atendimento = True)
```

| Argument | Type | Required | Default | What it does |
|---|---|---|---|---|
| `id` (positional) | text (id) | yes | — | name of the outcome; it appears in the result of the execution |
| `resultado` | text | no | empty | summary written in `fluxo_execucoes.resultado` and in the Case history |
| `encerra_atendimento` | boolean | no | `False` | `True` **also** closes the service: it closes the conversation and the Case in the same operation |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `id`/`resultado` | they appear in the Case history and in the metrics; the customer does not see them |
| `encerra_atendimento = False` (default) | the execution stays `concluida`; the conversation **continues** with the agent, without an active flow — the customer may enter another flow in the same Case |
| `encerra_atendimento = True` | closes the service: it closes conversation and Case and records `fechada_por = fluxo`; the customer's next message opens another conversation and another Case |
| (no reachable end) | what appears is `FLX51` (step without an action, the common case) or `FLX52` (unreachable step): there is no diagnostic of "a flow that never ends". A cycle of steps (always going back to the same step) is accepted by the compiler and only stops in the service |

Valid: the examples above. Invalid:

```python
fim("concluido", encerra = True)          # FLX12: unknown argument
fim("concluido", encerra_atendimento = "sim")   # FLX06: it has to be True/False
acao("ok", "Pronto", vai_para = fim("x", resultado = "a"))
acao("ok2", "Pronto", vai_para = fim("x", resultado = "b"))   # FLX16: same `fim` with different arguments
```

### 4.8 Combinators

The combinators build the **declarative IR** of the rule. They execute nothing in Starlark: whoever evaluates is the engine in native Rust (D2). That is what gives the measured latency (p95 1.7 µs) and what lets the future UI edit the logic without understanding code.

| Combinator | Form | True when |
|---|---|---|
| `igual` | `igual("etapa.campo", "valor")` | the value of the field, in canonical text (§5), is equal to the value — without leading or trailing spaces |
| `diferente` | `diferente("etapa.campo", "valor")` | the canonical value is different |
| `maior` | `maior("etapa.campo", "10")` | the numeric value is **greater**; a field that is not `numero` generates warning `FLX60` and the test is false if the text is not a number |
| `menor` | `menor("etapa.campo", "10")` | same, smaller |
| `contem` | `contem("etapa.campo", "atras")` | the field contains the segment, **ignoring case and accents** |
| `vazio` | `vazio("etapa.campo")` | the field was not filled, is null or has only spaces |
| `e` | `e(a, b, ...)` | every condition true (2 or more) |
| `ou` | `ou(a, b, ...)` | any condition true (2 or more) |
| `nao` | `nao(a)` | inverts (exactly 1 argument) |
| `funcao` | `funcao("nome")` | calls the file's `def nome(dados)` and uses the `True`/`False` returned |

Combination rules: `e`/`ou` may receive other combinators (free nesting, inside the 200 ms deadline); `funcao` may enter at any point; the field is always `etapa.campo` (`FLX21` if it is not) and the step and the field have to exist (`FLX22`).

Valid:

```python
decisao(
    id = "prioridade",
    se = e(
        igual("relato.afeta_agora", "sim"),
        nao(vazio("relato.resumo")),
        ou(contem("relato.resumo", "parado"), funcao("problema_grave")),
    ),
    entao = "urgente",
    senao = "normal",
)
```

Invalid:

```python
igual("periodo", "morning")                 # FLX21: the step is missing (`coleta.periodo`)
igual("coleta.periodo")                   # FLX21: the value is missing
maior("coleta.periodo", "10")             # valid, with warning FLX60 (the field is not numero)
nao(igual("coleta.periodo", "morning"), igual("coleta.periodo", "afternoon"))   # FLX21: `nao` receives 1
igual("coleta.data", "2026-01-01")        # FLX22: field does not exist in the step
```

### 4.9 Effects

An effect is what happens **outside** the flow: talking to the customer, warning the team, sending the conversation to another department. They sit in `ao_entrar` of the step or in `efeitos` of the action.

| Effect | Form | What it does | Delivery |
|---|---|---|---|
| `mensagem_ao_cliente` | `mensagem_ao_cliente("texto")` | sends fixed text to the customer, already interpolated | output queue of the conversation (`outbox`), after the turn answer; outside the turn, with a new `turn_id` |
| `notificar_whatsapp` | `notificar_whatsapp(para = "5521999990000", mensagem = "texto")` | sends a message to **another number** (team) | the flow's own queue (`fluxo_efeitos`), because the `outbox` is per conversation |
| `encaminhar` | `encaminhar("Logistics")` | transfers the conversation to the department (name in the org) | the same transfer operation of the turn; the Case **stays open** and the agent stops answering |
| `sincronizar_agenda` | `sincronizar_agenda("create", inicio = "{agendamento.data}", fim = "{agendamento.fim}")` | creates, updates or removes the Case's event in the calendar | the flow's own queue (`fluxo_efeitos`), delivered by HTTP to the calendar service (A-04); the engine only interpolates and enqueues |

**You configure → what happens in the service**

| You configure | In the service |
|---|---|
| `mensagem_ao_cliente` in `ao_entrar` | the customer receives the text on entering the step, **before** the agent answers |
| `mensagem_ao_cliente` in `efeitos` of an action | the text leaves together with the transition the action caused |
| `notificar_whatsapp` | the team receives it on the number indicated; `para` is required and needs a country code (`FLX28`) |
| `encaminhar` | the conversation goes to the department; the person who takes over sees the Case open; the agent stops answering in that conversation (D12) |
| `encaminhar("Logistics")` with the department stored with an accent | warning `FLX65` on publication (the name does not match) and effect `falhou` in the service; the matching ignores case and leading/trailing spaces, but **does not** ignore accents |
| `encaminhar` with a name that exists in two departments of the org | warning `FLX65` (the name does not say where to go) and effect `falhou` in the service |
| `sincronizar_agenda("create"...)` in `ao_entrar` | the event is born when the step is entered; use `ao_entrar` to create on the entry and `efeitos` of the action to create/update/remove on the exit |
| `sincronizar_agenda` with a fixed `inicio` outside ISO 8601 with a time zone | error `FLX29` on publication (an interpolated value is only checked in production and in the receiver) |
| `sincronizar_agenda("remove")` | removes the Case's event; it accepts no other argument (`FLX12`) |
| effect without a variable | warning `FLX58` (the team always receives the same text) |
| effect with a variable that does not exist | warning `FLX59` on publication; in the service, the segment comes out empty |
| delivery failure | the effect stays `falhou` with attempts and an increasing wait; **the transition is not undone** and the case becomes an event in the Case |

Valid: the example of `confirmar_entrega.star` (§11). Invalid:

```python
mensagem_ao_cliente()                                          # FLX11: falta o texto
notificar_whatsapp(para = "123", mensagem = "Order delivered") # FLX28: number without a country code
notificar_whatsapp(para = "5521999990000", mensagem = "Order delivered")  # valid, with warning FLX58
encaminhar()                                                   # FLX11: falta o departamento
enviar_email("x")                                              # FLX05: efeito desconhecido
mensagem_ao_cliente("Hello {cliente.nome}")                      # FLX25: `cliente.nome` does not exist; use {cliente.peer}
sincronizar_agenda("delete", inicio = "2027-01-10T18:00:00-03:00")  # FLX29: operation outside create/update/remove
sincronizar_agenda("create")                                  # FLX11: falta `inicio`
sincronizar_agenda("create", inicio = "10/01/2027 18:00")      # FLX29: it is not ISO 8601 with a time zone
sincronizar_agenda("create", inicio = "2027-01-10T18:00:00-03:00", fim = "2027-01-10T17:00:00-03:00")  # FLX29: fim before inicio
sincronizar_agenda("remove", titulo = "Visita")                # FLX12: remove accepts no other argument
```

**`sincronizar_agenda(operacao, ...)`**

| Argument | Rule |
|---|---|
| operation, positional | `create`, `update` or `remove`; anything else is an error (`FLX29`) |
| `inicio` | required in `create` and `update`; interpolated in production and it has to resolve to ISO 8601 **with a time zone** (`AAAA-MM-DDTHH:MM:SS-03:00`). A fixed value outside the format is error `FLX29`; an interpolated value is checked by the receiver |
| `fim` | optional; same format and after `inicio` (a fixed value compared on publication, error `FLX29`). Absent, the receiver uses the duration of the template and, without it, 60 minutes |
| `titulo`, `local` | optional interpolated text; the receiver limits it to 200 and 500 characters |
| `executor` | public id of the executor, optional and interpolated |
| `remove` | accepts no other argument (`FLX12`) |

The IR keeps the effect additively, in schema version 1, with the six fields always present: `{"tipo":"sincronizar_agenda","operacao":"create","inicio":"{agendamento.data}","fim":null,"titulo":"Visit {ficha.id}","local":null,"executor":null}`. The deduplication key remains `<no>/<índice>`: one declaration produces one effect per execution.

## 5. Field types and the data of an execution

The data stays in `fluxo_execucoes.dados_json`, in the format `{"etapa": {"campo": valor}}` (the same format POP Atende uses in `metadata_json`, which the rules already read). `def` receives exactly that dictionary.

| Type | Value kept | Canonical text (used by `igual`, `contem`, variable) | Observation |
|---|---|---|---|
| `texto` | string | the string itself, without leading or trailing spaces | customer text is **data**, never an instruction |
| `numero` | JSON number | `123`, `12.5` (decimal point, no trailing zero) | `maior`/`menor` only apply here |
| `data` | ISO 8601 string (`AAAA-MM-DD` or `AAAA-MM-DDTHH:MM:SS-03:00`) | the string itself | `data` comparison is by instant; `igual` compares the text |
| `booleano` | `true` / `false` | `sim` / `nao` | in the script, `igual(..., "sim")`, `"nao"`, `"true"`, `"false"`, `"1"` and `"0"` are accepted and normalised |
| `opcao` | string with the **id of the option** | the id of the option | `opcoes` is closed; a value outside is refused |
| `anexo` | object `{"nome", "tipo", "tamanho"}` | `nome` of the file | the content does not pass through the flow |

General rules:

- A value of the wrong type, an option outside the list or a field of another step: **refused with the list of errors**, nothing is written halfway.
- Above **64 KB** of `dados_json`, the action is refused (`fluxos.max_dados_bytes`).
- An empty field is absent: `vazio("etapa.campo")` covers not filled, `null` and only spaces.
- `contem` ignores case and accents (it is a search in customer speech); `igual` does **not** ignore them (it is a value comparison).

## 6. Rules: how they are evaluated

| | Combinator | `def` |
|---|---|---|
| Where the logic is | in the IR, as a JSON tree | in the script text, in Starlark |
| Who evaluates | the engine, in native Rust | Starlark, inside the deadline and the rule limits |
| Measured cost | p95 1.7 µs | ~same order, with the cost of a call |
| The future UI edits | yes, it is structure | no; it stays as advanced text |
| Determinism | total (declarative) | total (no clock/network/file/random) |
| Error in the evaluation | does not exist: missing field = empty | `FLXR01`/`FLXR02`/`FLXR03`, execution `falha` |

**Contract of a rule `def`:**

```python
def problema_grave(dados):
    resumo = dados.get("relato", {}).get("resumo", "").lower()
    return len(resumo) > 200
```

- Name: normal id (`[a-z][a-z0-9_]*`), never equal to a reserved name of the dialect (`FLX24`).
- A single argument, called `dados`.
- It returns `True` or `False`. Another value → `FLXR02` and execution `falha` (not "true by accident").
- It only reads `dados` and uses the pure functions of the closed list (§3.3). It does not write: it is a rule, not an effect.
- It may contain `if`, `for`, `return`, `len`, `.get(...)`, comparison. It cannot have recursion.
- `funcao("nome")` is the only way to use the `def` in a decision; calling `problema_grave(dados)` in the script body is not allowed (there is no data on the load).

**Order of evaluation of a decision:** the engine reads the current data (snapshot of the execution), evaluates the tree, follows `entao` or `senao`. Each pass writes the event `decisao_resolvida` with the result and the destination. If the destination is another decision, it repeats — up to 10 jumps (`FLXR04`). The execution does **not** stay in memory between turns.

### 6.1 Combinators: exact semantics

The combinators are IR and are evaluated in native Rust (`poph_flows::evaluate`), without going through Starlark. The field is always written `etapa.campo`; outside that format the rule is `regra_invalida` (a defect of the author).

| Combinator | True when | Missing field / `null` |
|---|---|---|
| `igual(campo, literal)` | the canonical text of the field (§5) is equal to the literal, without leading or trailing spaces. Boolean accepts `sim`/`nao`, `true`/`false`, `1`/`0`. A list is never equal | false |
| `diferente(campo, literal)` | the opposite of `igual` | **true** (what does not exist differs from the literal) |
| `maior(campo, literal)` / `menor(campo, literal)` | the field is a number and the comparison holds | false |
| `contem(campo, literal)` | the canonical text contains the segment, ignoring case and accents; in a **list**, some item contains it | false |
| `vazio(campo)` | not filled, `null`, only spaces, or a list without items | **true** |
| `e(a, b, …)` / `ou(a, b, …)` / `nao(a)` | what is expected, with short-circuit | they combine the results above |

Details the author needs to know:

- **`igual` is exact** (it distinguishes case, keeps accents); **`contem` normalises** both — it is a search in customer speech.
- **Nesting**: `e`/`ou` receive two or more conditions, `nao` receives exactly one; outside that it is `regra_invalida` (`FLX21` already warns on publication when the IR comes from the text).
- **Depth**: the evaluation stops at **32 levels** with `regra_invalida`, instead of blowing the native stack. The published IR has at most `MAX_NOS` nodes, so that only happens with an IR written by hand.
- **Determinism**: the same rule with the same data gives the same result, always — there is no clock nor random on the path.

### 6.2 Number × text

| Situation | Result |
|---|---|
| Numeric field × numeric literal | compares by the number (`maior`, `menor`) |
| **Text field that is a number** (`"12"`) × numeric literal | compares by the number: `"12"` is greater than `"9"` |
| Text field that **is not a number**, list, object or boolean | **false** (it is the `FLX60` warning on publication: the author probably got the field type wrong) |
| Literal that **is not a number** (`maior("x", "muito")`) | **error** `regra_invalida` — the rule could never be true, it is a defect of the author |
| `igual` between a field boolean and the literal `sim`/`nao`/`true`/`false`/`1`/`0` | compares by the normalised boolean |

### 6.3 How the `def` runs (deadline, isolation and cost)

- The script is loaded **once** (`poph_flows::rules::RuleEvaluator::new`) and the frozen module serves every rule of that pass — one load per revision, not one per node.
- The `def` receives the data as a **concrete dictionary**: what the customer wrote enters as a **value**, never as code. There is no `eval`, and the dialect does not reach a clock, network, file nor random (§3.3).
- Rule limits: **10,000 ticks**, **1 MiB** of heap, **128** of stack and a **200 ms** deadline.
- **The Starlark deadline is not preemptive**: a single huge allocation happens before the heap check. That is why the `def` (and the load of the script) runs in its own thread, and the caller waits at most the deadline plus a margin of **25 ms**; if it is exceeded, the rule answers `regra_limite` at once and the abandoned thread ends on its own. It is what guarantees the service turn even with a pathological script published.
- Cost measured on this station with `cargo test -p poph-flows --release --test regras p95 -- --nocapture`: combinators **p50 0.20 µs / p95 0.21 µs** and `def` with thread and deadline **p50 32 µs / p95 47 µs**; in the test build (the one of the CI), combinators **p50 2.8 µs / p95 2.9 µs** and `def` **p50 115 µs / p95 147 µs**. The cost of the `def` is almost all the thread with the deadline; both stay below the target of **200 µs p95** measured in FX-01 and far below the 200 ms ceiling. In the FX-01 spike (release, module already loaded) the combinator measured p95 1.7 µs.

### 6.4 What the engine does with the error

A rule error does **not** bring down the process nor the turn, and becomes one of two API codes:

| Situation | Error | Execution failure | Outcome |
|---|---|---|---|
| `funcao` without `def`, `def` that returned something that is not `True`/`False`, `def` that crashed (missing key, division by zero), literal that is not a number, field outside the `etapa.campo` format | `regra_invalida` (HTTP 400) | `FLXR01`/`FLXR02` | execution `falha`, Case **open** |
| ticks, heap, call stack or deadline exceeded | `regra_limite` (HTTP 400) | `FLXR03` | execution `falha`, Case **open** |

Whoever marks the execution as `falha` and writes the event `execucao_falhou` is the engine (FX-14); the evaluation only returns the typed error. The same outcome applies to a cycle of decisions and to exceeding the jump cap (§6.5).

### 6.5 Decisions, end, abandonment and effects in the same pass

| What happens | In the service |
|---|---|
| the action leads to a decision | the decision is evaluated with the data already recorded and the branch is followed **in the same pass**, without an intermediate action; each resolved decision writes `decisao_resolvida` with the result and the destination |
| two or more decisions in a chain | followed up to the jump cap (`fluxos.max_saltos_decisao`, 10 by default); past the cap, or going back to a decision already visited in the same pass (cycle), the execution stays `falha` with the reason in the history |
| the execution reaches a `fim(...)` | the execution stays `concluida`, with the `resultado` of the end, and writes `execucao_concluida`; only with `encerra_atendimento = True` does the engine **ask** for the closing of the service, and whoever closes conversation and Case is the writer |
| the agent or the attendant abandons (`fluxo_abandonar`) | the execution stays `abandonada` with the reason in the history, writes `execucao_abandonada` and fires **no** effect at all; an abandonment without a reason is refused |
| effects of `acoes[].efeitos` | they enter the queue **after** the transition is accepted, in the declared order |
| effects of `etapas[].ao_entrar` | they enter the queue on entering the step, **before** any of its fields |

Each effect has a **key** that identifies it (`node + index`: `acao:coleta.confirmar/0`, `etapa:coleta/0`): the same transition repeated does not generate a second message. An effect that fails does not undo the transition (L11) — the queue tries again and the case becomes an event in the Case.

## 7. Variables in the messages

There are only three forms, and only in the texts that are sent:

| Variable | Worth | Example of use |
|---|---|---|
| `{etapa.campo}` | the value of a field already recorded, in canonical text (§5) | `"Confirmando o pedido {identificacao.pedido}."` |
| `{ficha.id}` | the id of the Case of the service | `"(ficha {ficha.id})"` for the team to locate it |
| `{cliente.peer}` | the identifier of the customer in the channel (on WhatsApp, the number) | `"Cliente {cliente.peer} pediu retorno."` |

Where they interpolate: `mensagem_ao_cliente(texto)`, `notificar_whatsapp(mensagem = ...)` and the arguments `inicio`, `fim`, `titulo`, `local` and `executor` of `sincronizar_agenda`. **In any other text** (`nome`, `rotulo`, `instrucao`, `quando`, `nao_quando`, `descricao`, `resultado`, `ajuda`), `{...}` is an **error** (`FLX26`): those texts are read as they are by the agent, by the Jev and by the screens.

Behaviour:

- A step/field variable that **does not exist** in the flow: warning on publication (`FLX59`); in the service, it comes out **empty** (the PRD asks for a warning instead of silence, as it was in POP Atende).
- A field variable **not yet filled**: it comes out empty, and that is normal (the text is assembled at the moment of the send).
- A variable of the **step itself** in `ao_entrar`: it comes out empty by definition, because `ao_entrar` fires before the step is filled — warning `FLX63`.
- Invalid format (`{pedido}`, `{coleta}`, `{cliente.nome}`): error `FLX25`.
- Customer field text is **never** reinterpreted: if the customer writes `{ficha.id}`, that enters the datum as text and is not substituted.

## 8. The compiled structure (IR)

### 8.1 Schema rules

- `schema_versao = 1`, at the top. The engine reads every published version; the number only changes on an incompatible change.
- **Future change only additive:** a new field is optional, with a defined default; no existing field changes meaning nor is reinterpreted. An unknown field in a newer IR is ignored with a warning in the log, never an error.
- IDs in text; rules serialisable in JSON (no free-text expression inside the IR — the free text stays in `defs[].fonte`).
- **One IR, one revision:** the IR lives in `fluxo_revisoes.definicao_json` next to `fonte` and `fonte_sha256`. The IR is not recalculated at execution: it is written on publication and recompiled only to check equality (`ir_divergente` if it diverges).
- **The IR does not carry an event actor.** What exists is `atores_acao` (step) and `ator` (action), which answer "who may act here" (D5). The **event** actor of the Case (`agente`/`atendente`/`sistema`/`jev`/`admin`) is written in `ficha_eventos.ator_tipo` at the moment of the event, not in the flow.

### 8.2 The schema, field by field

| Path | Type | Required | What it is |
|---|---|---|---|
| `schema_versao` | number | yes | `1` |
| `fluxo.id` | text | yes | id of the flow (slug in the org) |
| `fluxo.nome` | text | yes | readable name |
| `fluxo.descricao` | text | no | catalogue sentence |
| `gatilho.quando` | text | yes | positive criterion of the G9 |
| `gatilho.nao_quando` | text | no | negative criterion |
| `gatilho.exemplos` | list of texts | no | typical lines |
| `inicio` | text | yes | id of the entry step |
| `etapas[].id` / `.nome` / `.instrucao` | text | id and nome yes; instrucao no | — |
| `etapas[].atores_acao` | list of `"agente"`/`"atendente"` | yes, default `["agente"]` | who executes an action |
| `etapas[].campos[]` | list of field | no | see below |
| `campos[].id` / `.rotulo` | text | yes | — |
| `campos[].tipo` | `texto`/`numero`/`data`/`booleano`/`opcao`/`anexo` | yes | — |
| `campos[].obrigatorio` | boolean | yes, default `false` | — |
| `campos[].opcoes` | list of texts | no | only with `tipo = "opcao"` |
| `campos[].ajuda` | text | no | editing hint; no effect in the service |
| `etapas[].acoes[].id` / `.rotulo` | text | yes | — |
| `acoes[].exige` | list of texts | yes, default `[]` | fields of the step itself |
| `acoes[].ator` | `"agente"`/`"atendente"`/`null` | yes, default `null` (any actor of the step) | — |
| `acoes[].vai_para` | destination (below) | yes | where the action leads |
| `acoes[].efeitos` | list of effect | yes, default `[]` | — |
| `etapas[].ao_entrar` | list of effect | yes, default `[]` | — |
| `decisoes[].id` | text | yes | — |
| `decisoes[].se` | rule (below) | yes | — |
| `decisoes[].entao` / `.senao` | destination | yes | — |
| `fins[].id` / `.resultado` | text | id yes; resultado may be `null` | — |
| `fins[].encerra_atendimento` | boolean | yes, default `false` | — |
| `defs[].nome` | text | yes | name of the `def` |
| `defs[].fonte` | text | yes | the script excerpt, recompiled on the load |

In the IR **generated by the compiler** (FX-10), every field of this table appears, with the default materialised. The optional texts come out as `null` (`fluxo.descricao`, `etapas[].instrucao`, `campos[].ajuda`, `gatilho.nao_quando`, `fins[].resultado`, `acoes[].ator`), the lists as `[]`, the booleans as `false` and `etapas[].atores_acao` as `["agente"]`. The example of §8.3 came from the spike validator, which omitted the empty keys — the production IR materialises the defaults, and it is that shape that goes to `definicao_json` and that the recompilation has to reproduce byte by byte.

Two **order** rules, which make the serialisation comparable:

- `etapas`, `decisoes` and `defs` come out in the order of the script; `fins` in the order of the first appearance.
- The fields of each object come out in the order of the schema above (the IR uses no map anywhere).

The comparison of `carregar` (FX-10) is between the **canonical JSON** (compact, without spaces) of the stored IR and the one of the recompilation. Formatting of the file (indentation) does not count as divergence; any value, order or presence of a field does.

**Destination** (`vai_para`, `entao`, `senao`, and what `fim` becomes inside them):

```json
{"tipo": "etapa",    "id": "confirmacao"}
{"tipo": "decisao",  "id": "classificar"}
{"tipo": "fim",      "id": "concluido", "resultado": "Visita agendada", "encerra_atendimento": true}
```

**Rule** (`se`): one node per combinator. `campo` is always `"etapa.campo"` in text.

```json
{"tipo": "igual",     "campo": "relato.afeta_agora", "valor": "sim"}
{"tipo": "diferente", "campo": "coleta.periodo",     "valor": "morning"}
{"tipo": "maior",     "campo": "pedido.valor",       "valor": "1000"}
{"tipo": "menor",     "campo": "pedido.valor",       "valor": "10"}
{"tipo": "contem",    "campo": "relato.resumo",      "valor": "late"}
{"tipo": "vazio",     "campo": "relato.resumo"}
{"tipo": "e",         "args": [ ... ]}
{"tipo": "ou",        "args": [ ... ]}
{"tipo": "nao",       "args": [ ... ]}
{"tipo": "funcao",    "nome": "problema_grave"}
```

**Effect:**

```json
{"tipo": "mensagem_ao_cliente", "texto": "I will confirm the delivery of order {identificacao.pedido} with you."}
{"tipo": "notificar_whatsapp",  "para": "5521999990000", "mensagem": "Order {identificacao.pedido} delivered (ficha {ficha.id})."}
{"tipo": "encaminhar",          "departamento": "Logistics"}
{"tipo": "sincronizar_agenda", "operacao": "create", "inicio": "{agendamento.data}", "fim": null, "titulo": "Visit {ficha.id}", "local": null, "executor": null}
```

`encaminhar` keeps the **name** of the department; the department id at the moment of publication goes to `fluxo_revisoes.resolucoes_json` (the same mechanism foreseen in PRD §7.1). A department that does not exist in the org is a warning on publication and an effect `falhou` in the service, with an event.

### 8.3 Real example: IR of `agendar_visita.star`

Below, the IR as the spike validator generated it (it omits the empty keys). The **production** shape, with the defaults materialised, is the golden one that the compiler test compares: `tests/fluxos/ir/agendar_visita.json` — it is that one that goes to `definicao_json` and that the recompilation needs to reproduce:

```json
{
  "decisoes": [],
  "defs": [],
  "etapas": [
    {
      "acoes": [
        {
          "exige": [
            "endereco",
            "periodo"
          ],
          "id": "confirmar",
          "rotulo": "Complete data",
          "vai_para": {
            "id": "confirmacao",
            "tipo": "etapa"
          }
        },
        {
          "id": "desistir",
          "rotulo": "Customer gave up",
          "vai_para": {
            "id": "desistencia",
            "resultado": "Customer gave up",
            "tipo": "fim"
          }
        }
      ],
      "campos": [
        {
          "id": "endereco",
          "obrigatorio": true,
          "rotulo": "Full address",
          "tipo": "texto"
        },
        {
          "id": "periodo",
          "obrigatorio": true,
          "opcoes": [
            "morning",
            "afternoon"
          ],
          "rotulo": "Period",
          "tipo": "opcao"
        }
      ],
      "id": "coleta",
      "instrucao": "Ask for the address and the preferred period. One question at a time.",
      "nome": "Collect data"
    },
    {
      "acoes": [
        {
          "id": "ok",
          "rotulo": "Visit agreed",
          "vai_para": {
            "id": "concluida",
            "resultado": "Visit booked",
            "tipo": "fim"
          }
        }
      ],
      "id": "confirmacao",
      "instrucao": "Repeat the agreed address and period and ask the customer to confirm.",
      "nome": "Confirm visit"
    }
  ],
  "fins": [
    {
      "encerra_atendimento": false,
      "id": "desistencia",
      "resultado": "Customer gave up"
    },
    {
      "encerra_atendimento": false,
      "id": "concluida",
      "resultado": "Visit booked"
    }
  ],
  "fluxo": {
    "descricao": "Books a technical visit at the customer's address.",
    "id": "agendar_visita",
    "nome": "Book visit"
  },
  "gatilho": {
    "exemplos": [
      "I wanted to book a visit",
      "can you come here tomorrow?"
    ],
    "nao_quando": "They only want to know the price or the deadline, without asking for a visit.",
    "quando": "The customer wants to book, reschedule or cancel a technical visit."
  },
  "inicio": "coleta",
  "schema_versao": 1
}
```

### 8.4 Real example: decision with a combinator and a `def`

Excerpt of the IR of `triagem_suporte.star`:

```json
{
  "decisoes": [
    {
      "entao": {
        "id": "urgente",
        "tipo": "etapa"
      },
      "id": "classificar",
      "se": {
        "args": [
          {
            "campo": "relato.afeta_agora",
            "tipo": "igual",
            "valor": "sim"
          },
          {
            "nome": "problema_grave",
            "tipo": "funcao"
          }
        ],
        "tipo": "e"
      },
      "senao": {
        "id": "normal",
        "tipo": "etapa"
      }
    }
  ],
  "defs": [
    {
      "nome": "problema_grave",
      "fonte": "def problema_grave(dados):\n    # Advanced rule: receives the flow data and returns True or False.\n    # It only reads what is in the Case; it has no clock, network, file nor random.\n    resumo = dados.get(\"relato\", {}).get(\"resumo\", \"\").lower()\n    for palavra in [\"stuck\", \"does not open\", \"lost\", \"urgent\"]:\n        if palavra in resumo:\n            return True\n    return len(resumo) > 200"
    }
  ]
}
```

Notice two things: (1) `se` is a tree of combinators with the `funcao` as a leaf — the future UI edits the tree and ignores the text of the `def`; (2) `defs[].fonte` keeps the exact text, so that the engine recompiles it and checks the IR.

## 9. Canonical form and round trip

Two different operations, on purpose:

| Operation | Input | Output | Comments |
|---|---|---|---|
| **Format** (`POST /flows/format`, CLI `poph flow formatar`) | script text | the same script, formatted | **preserved** |
| **Generate** (future UI, from the IR) | IR | script | **lost** (the IR keeps no comment) |

Rules of the canonical form (for the formatter, FX-29):

- Order of the declarations preserved: `fluxo`, `etapa`/`decisao` in the order of the file, `def` at the end.
- `campo`/`acao`/`fim` with the two (one) first positional arguments; the rest named.
- `True`/`False`, double quotes, 4 spaces of indentation, one blank line between declarations, trailing comma kept in multi-line lists.
- Accents preserved exactly.
- Round trip (A2 of the PRD): `texto → IR → texto → IR` produces **the same IR**.

## 10. Diagnostics

**Closed** list: every diagnostic has a code; a new code enters here first. Publishing requires **zero errors**; a warning does not block. The message is in Portuguese, with the suggestion of what to fix (the exact format of the response is in `API.md`, when the route exists — FX-27).

The list is checked in **two directions**, and the point of the diagnostic changes with it:

| Direction | Input | Where the diagnostic points | Codes |
|---|---|---|---|
| **Compiler** (FX-10) | the script text | **line and column** of the excerpt (`linha`/`coluna`, 1-based) | `FLX01`–`FLX29`, `FLX51`–`FLX64` |
| **Validator** (FX-11) | an **IR** already compiled | **node path** in the structure (`etapas[2] (id "entrega") > acoes[1] > vai_para`), without line and without column | the semantic ones: `FLX14`–`FLX19`, `FLX21`–`FLX23`, `FLX25`, `FLX27`, `FLX29`, `FLX51`–`FLX55`, `FLX59`–`FLX63`, `FLX65` |

The validator exists for the structure that did **not** go through the compiler now: an imported flow, an old revision, an IR written by hand. See §10.4. The codes that only make sense in the text (`FLX01`–`FLX13`, `FLX20`, `FLX24`, `FLX26`, `FLX28`, `FLX56`–`FLX58`, `FLX64`) are not re-emitted over the IR: there the shape is already guaranteed, and the long-text and trigger ones are writing hints, which the compiler already gave on publication.

### 10.1 Errors (they block the publication)

| Code | When it appears | Message (English translation of the pt-BR text the product prints) |
|---|---|---|
| `FLX01` | invalid syntax; the parser points line and column | "Syntax error on line 12, column 5: the `[` list is not closed." |
| `FLX02` | source above 32 KB | "The script is 41 KB and the limit is 32 KB. Shorten the instruction texts or split the flow in two." |
| `FLX03` | construction outside the dialect: `load`, `while`, `lambda`, `class`, `try`, `import`, `raise`, f-string, `**` | "`load` is not part of the flow language. A flow does not import another file." |
| `FLX04` | limit exceeded on the load (ticks, heap, depth, deadline) | "The script ran too long while being loaded (1 s deadline). Only declarations belong at the top of the file; check whether a `def` has a long loop." |
| `FLX05` | item at the top that is not a declaration; unknown declaration; declaration inside `def` | "Only `fluxo(...)`, `etapa(...)` and `decisao(...)` may appear at the top of the file; remove the assignment on line 3." |
| `FLX03` (note) | `for` and `if` at the top are refused by the parser (they would not reach `FLX05`), and come out with `FLX03` | "`load` is not part of the flow language. A flow does not import another file." |
| `FLX06` | value with the wrong type in an argument (list, text, boolean) | "`obrigatorio` of field `coleta.cep` has to be `True` or `False`, not text." |
| `FLX07` | name that does not exist in the dialect (`open`, `time`, `print`, `getattr`…) | "`time` does not exist in the flow language: the script has no clock. Use the flow fields to decide." |
| `FLX10` | `fluxo(...)` missing or more than one | "The file does not declare `fluxo(...)`. One file is one flow: start with `fluxo(id = ..., nome = ..., inicio = ...)`." |
| `FLX11` | required argument missing | "`fluxo` did not receive `inicio`: state the id of the step where the service starts." |
| `FLX12` | unknown argument (catches typing errors) | "`campo` has no argument `obligatorio`. Use `obrigatorio`." |
| `FLX13` | id outside the format (2 to 64, `[a-z][a-z0-9_]*`) | "The id `Agendar Visita` is not valid: use lowercase letters, digits and `_`, for example `agendar_visita`." |
| `FLX14` | repeated id (step, decision, field in the step, action in the step) | "The id `coleta` is declared twice. Every step, decision, field and action has a unique id in its scope." |
| `FLX15` | destination that does not exist in `inicio`, `vai_para`, `entao`, `senao` | "Action `coleta.confirmar` goes to `confirmacao_final`, which does not exist. Use the id of a step or of a decision." |
| `FLX16` | the same `fim` declared with different arguments | "The end `concluido` appears with a different `resultado` in two places; use the same `fim(...)` in both actions." |
| `FLX17` | `exige` cites a field that does not exist in the step | "Action `coleta.confirmar` requires `cep`, which is not a field of step `coleta`." |
| `FLX18` | problem in the `opcoes`: `opcao` with fewer than 2, repeated option, `opcoes` in a field that is not `opcao` | "Field `coleta.periodo` is `opcao` and needs at least two `opcoes`." |
| `FLX19` | invalid rule or actor: `se` is not a combinator nor `funcao`; `funcao` cites a `def` that does not exist; actor outside `atores` of the step | "Action `coleta.confirmar` belongs to actor `atendente`, which is not in `atores` of step `coleta`." |
| `FLX20` | unknown field type | "Field `coleta.cep` has type `telefone`; use texto, numero, data, booleano, opcao or anexo." |
| `FLX21` | malformed combinator: field outside `etapa.campo`, wrong arity (`e`/`ou` < 2, `nao` ≠ 1), unknown combinator | "`igual` needs `etapa.campo` and a value: `igual("coleta.periodo", "morning")`." |
| `FLX22` | combinator cites a step or field that does not exist | "The rule compares `relato.cep`, but step `relato` has no field `cep`." |
| `FLX23` | cycle between decisions (including a decision that points at itself) | "The decisions form a cycle: `a → b → a`. A flow cannot go back to a decision already evaluated." |
| `FLX24` | `def` outside the format: it is not `def nome(dados)`, uses a reserved name of the dialect, or repeats the name of another `def` | "`def problema_grave(dados, extra)` has to receive a single argument called `dados`." |
| `FLX25` | variable with an invalid format — including a reserved prefix with a field that does not exist (`{cliente.nome}`, `{ficha.aberta_em}`): only `{ficha.id}` and `{cliente.peer}` are valid | "`{cliente.nome}` does not exist. The variables are `{etapa.campo}`, `{ficha.id}` and `{cliente.peer}`." |
| `FLX26` | `{...}` in text that does not interpolate | "The `instrucao` of step `coleta` contains `{...}`, but an instruction does not interpolate: the agent reads the text as it is. Use a variable only in `mensagem_ao_cliente`, `notificar_whatsapp` and `sincronizar_agenda`." |
| `FLX27` | above 60 nodes (steps + decisions + ends) | "The flow has 72 nodes and the limit is 60. Merge similar steps or split the flow." |
| `FLX28` | `notificar_whatsapp` with an invalid number | "The number `123` does not work: use digits with a country code, for example `5521999990000`." |
| `FLX29` | malformed `sincronizar_agenda`: operation outside `create`/`update`/`remove`, fixed `inicio`/`fim` outside ISO 8601 with a time zone, `fim` that is not after `inicio` (the validator repeats it over the IR) | "`sincronizar_agenda` has no operation `delete`: use `create`, `update` or `remove`." |

### 10.2 Warnings (they do not block)

| Code | When it appears | Message (English translation of the pt-BR text the product prints) |
|---|---|---|
| `FLX51` | step without any action | "Step `confirmacao` has no action: the service does not leave it. Add an `acao(...)` with `vai_para`." |
| `FLX52` | step or decision unreachable from `inicio` | "Step `confirmacao` is not reachable from `inicio = "coleta"`. Check the `vai_para` entries." |
| `FLX53` | field that no action requires and no rule reads | "Field `coleta.periodo` is required by no action and read by no rule: nobody uses the value." |
| `FLX54` | `igual`/`diferente` comparing with a value outside the `opcoes` | "Decision `classificar` compares `relato.afeta_agora` with `talvez`, which is not one of the options (sim, nao): the test never matches." |
| `FLX55` | condition that always gives the same result (`igual` and `diferente` of the same field/value in the same conjunction; the same test repeated in a disjunction) | "Decision `classificar` cannot be true and false at the same time for `relato.afeta_agora`." |
| `FLX56` | trigger without `exemplos` | "The trigger has no `exemplos`: with 2 or 3 typical lines the Jev gets it right more often." |
| `FLX57` | trigger without `nao_quando` | "The trigger has no `nao_quando`: say in which situation the flow must NOT start." |
| `FLX58` | `notificar_whatsapp` without any variable | "The notification to the team uses no variable: it will always receive the same text, without knowing which service it is about." |
| `FLX59` | step/field variable that does not exist in the flow | "The message uses `{identificacao.numero_pedido}`, but step `identificacao` has no such field: in the service it comes out empty." |
| `FLX60` | `maior`/`menor` on a field that is not `numero` | "The rule compares `coleta.periodo` with `maior`, but the field is text: change the type to `numero` or use `igual`." |
| `FLX61` | `def` defined and not used | "Function `problema_grave` is used by no decision: call it with `funcao("problema_grave")` or delete it." |
| `FLX62` | actor listed in the step without any action of theirs | "Step `triagem` allows `atendente`, but no action belongs to that actor: in practice they have nothing to do here." |
| `FLX63` | `ao_entrar` uses a variable of the step itself | "`ao_entrar` of step `confirmacao` uses `{confirmacao.recebido}`, which is only filled inside the step itself: the message goes out with empty text." |
| `FLX64` | text above the recommended length (`quando`/`nao_quando` > 400; `instrucao` > 1000) | "The `instrucao` of step `coleta` has 1,240 characters; up to 1000 is recommended, because this enters the prompt on every turn." |
| `FLX65` | `encaminhar(...)` cites a department the organisation does not have, or a name that matches more than one department | "The forwarding sends the service to department `Logistics`, which does not exist in this organisation: the effect will fail in the service. Check the department name." |

`FLX65` is the only code that is born **only** over the IR, on publication: it depends on the list of departments of the organisation, which the script text does not know. See §4.9 and §10.4.

### 10.3 Execution failures (they are not publication diagnostics)

| Code | What happened | Effect |
|---|---|---|
| `FLXR01` | the `def` raised an error (missing key without `.get`, division by zero, unexpected type) | execution `falha`, with the error in the event; the Case stays open |
| `FLXR02` | the `def` returned something that is not `True`/`False` | execution `falha`; never "true by accident" |
| `FLXR03` | rule limit exceeded (ticks, heap, 200 ms deadline) | execution `falha` |
| `FLXR04` | more than 10 decision jumps in the same pass | execution `falha` with the path travelled |
| `FLXR05` | unreadable `dados_json` or value of an invalid type written in the execution | execution `falha`; nothing is overwritten |
| `FLXR06` | stored IR diverges from the recompilation of the text (`ir_divergente`) | execution `falha` **closed**: the engine does not guess which of the two is right |

An **effect** failure (message, notification, forwarding) is not an execution failure: it stays `falhou`, with attempts and an event in the Case, and the transition keeps applying (PRD L11).

### 10.4 Revalidation of an IR and department resolution (FX-11)

Two pure operations work over the IR, without a database, without network, without clock and without file:

| Operation | What it does | When it runs |
|---|---|---|
| `validar(ir) -> [diagnostic]` | checks repeated ids, destination/start/`exige`, options, actor, combinator and rule field, `funcao` without `def`, message variable (format, existing field, the step itself), decision cycle, node cap; it warns about a step without an action, unreachable node, unused field, value outside the options, contradictory condition, text comparison, unused `def` and a variable that comes out empty | import, IR of an old revision, checking of a structure written by hand — it is **not** needed for the IR that has just been compiled (the compiler already checked it, in the text) |
| `resolver_departamentos(ir, departamentos da org)` | translates each name cited in `encaminhar(...)` into the department id; it returns one resolution per name, with an empty `departamento_id` when it does not match a single one | publication (writes `fluxo_revisoes.resolucoes_json`, FX-09) |

**The point of the diagnostic in the revalidation is the node path**, because there is no text to point line and column:

| Path | Where it is |
|---|---|
| `inicio` | the `inicio` field of the flow |
| `fluxo (id "agendar_visita")` | the whole flow (node cap) |
| `etapas[2] (id "entrega")` | the step |
| `etapas[2] (id "entrega") > campos[0]` | the field |
| `etapas[2] (id "entrega") > acoes[1] > vai_para` | the destination of the action |
| `etapas[2] (id "entrega") > acoes[1] > exige` | the `exige` list |
| `decisoes[0] (id "classificar") > se > args[0]` | the condition inside the combinator |
| `etapas[1] (id "confirmacao") > ao_entrar[0] > texto` | the variable inside the message |
| `fins[1] (id "concluido")` | the outcome |
| `defs[0] (nome "problema_grave")` | the rule function |

**Order of the diagnostics:** the ones that point at nodes come out in the order of the nodes of the IR (steps, then decisions, then ends); the graph ones (cycle, reach), the cap, and the usage ones (field and `def`) come afterwards. The same IR always produces the same list.

**Another difference in relation to the compiler:** the revalidation compares the **destination to an end** with the declaration in `fins` (`FLX16`) and refuses an end that is not declared (`FLX15`) — in the IR the same `fim` appears twice (in the destination and in the list), and the two copies have to say the same thing.

**Department matching:** it ignores leading and trailing spaces and case; **accents count** (an accented letter makes the stored name different from the one written in the script). A name that does not match or that matches more than one department comes out with `FLX65` and without an id: publication writes the empty resolution and the service records the effect as `falhou`, with an event in the Case (the transition is not undone, L11).

## 11. The three example flows

| File | What it teaches |
|---|---|
| [`tests/fluxos/exemplos/agendar_visita.star`](../tests/fluxos/exemplos/agendar_visita.star) | the minimal shape: header, trigger, two steps, two ends |
| [`tests/fluxos/exemplos/triagem_suporte.star`](../tests/fluxos/exemplos/triagem_suporte.star) | decision in both forms: combinator (`e`/`igual`) and `def`; three ends |
| [`tests/fluxos/exemplos/confirmar_entrega.star`](../tests/fluxos/exemplos/confirmar_entrega.star) | effects: message to the customer with a variable, `notificar_whatsapp` to the team with `{ficha.id}`, `encaminhar` to another department and an end that closes the service |

The three are loaded by the validator and end with no diagnostic at all; the IR of each one is generated by `poph flow ir`.

> **Language of the examples.** The example scripts shown in this document are translated, including the labels and
> sentences the operator writes. The files published under `tests/fluxos/exemplos/` are golden test inputs and keep
> the Brazilian Portuguese strings they were created with; the IR samples above mirror this document, not the
> bytes of those files.

The **41 compiler diagnostics** (`FLX01`–`FLX29`, `FLX51`–`FLX64`) each have a mutated case that triggers them, in the test folder of the crate; `FLX65` has a case over the IR (§10.4). The execution failures (`FLXR01`–`FLXR06`) belong to the engine (FX-13 onwards) and are not covered by those validators.

## 12. What changes in relation to POP Atende

| Before (POP Atende) | Now (Harness) | Practical effect |
|---|---|---|
| Flow of the agent / org template with association | Flow of the **org**, permission per agent | changing the agent does not lose the flow; releasing or denying is a list |
| A Case is only born with the flow | A Case is born with the **conversation** | every service has a record; the flow is a sub-item |
| `next_step: "closed"` closes the Case; state `closing_pending` | `fim(...)` concludes only the **execution**; closing is explicit (`encerra_atendimento = True`) | the customer may have several flows in the same service |
| Several active Cases per conversation (up to 3 in the prompt) | **one active execution** per Case | smaller prompt, without ambiguity |
| `completion` `auto`/`any`/`all` | only the automatic behaviour (the only one actually used) | fewer options, same effect as the canonical one |
| Actors `client`, `provider`, `operator`, `system` | `agente` and `atendente` (and `sistema` only as an event actor) | the customer is never an actor; an external provider is out |
| Automatic transition by breadth-first search, executing intermediate actions | **removed**: error with the valid actions | the agent only advances what it asked for |
| Conditional in `pop_expr` (text) or a simple rule | declarative combinators **or** `def` | the UI edits the declarative part; the advanced one stays as code |
| Notification and forwarding as "satellite" nodes linked by edges | **effects** inside the action or the `ao_entrar` | it becomes clear what each action fires |
| A variable that does not exist becomes empty, without a warning | empty **and** a warning on publication (`FLX59`) | fewer crooked messages reaching the customer |
| Initial step marked by `is_entry` | `inicio = "id"` in `fluxo(...)` | there is no way to forget to mark the entry |
| Free expression in `def` with access to product helpers | pure `def`, one `dados` argument, without clock/network/file/random | deterministic and testable rule |
| Executor/assignment, calendar, PDF, providers | **out** | smaller scope; they come back through their own specification |

## 13. Contract open points (for the maintainer to decide)

These are choices that this document closes one way, but that belong to the owner of the contract. If any of them changes, the IR and the compiler change before FX-10; none blocks FX-04.

| # | Subject | What I adopted | Why / what changes if it is something else |
|---|---|---|---|
| P1 | Where `inicio` and `gatilho` sit in the IR | **hoisted**: in the script they are arguments of `fluxo(...)`; in the IR they become top-level keys (`inicio`, `gatilho`) | it follows D4 and keeps the example of PRD §5.1 valid. If you prefer everything inside `fluxo{}`, the schema and the compiler change |
| P2 | Names of the actors in the IR | `etapas[].atores_acao` and `acoes[].ator` | it avoids the ambiguous "actor" field of D5; the event actor does not enter the IR |
| P3 | Order and shape of `fins[]` | order of the first appearance; without `tipo` inside the array (the discriminant only exists inside `vai_para`) | it leaves `fins[]` as a catalogue, not as a destination |
| P4 | How a decision uses a `def` | `funcao("nome")`, with the `def` outside the rule | the direct call `problema_grave(dados)` does not exist on the load (there is no data); `funcao` is serialisable in JSON |
| P5 | `senao` mandatory in the decision | **yes**, always | a decision without `senao` leaves the service without a destination; the engine does not invent one |
| P6 | Cycle between decisions | **publication error** (`FLX23`), stricter than PRD §6.4 (which treats it as an execution failure) | it catches the mistake before a customer reaches it; the failure `FLXR04` remains for the chaining above 10 |
| P7 | Text comparison | `igual` exact (it only removes leading/trailing spaces, distinguishes case); `contem` ignores case **and** accents | `contem` is for customer speech; `igual` is for an option value. If you want everything insensitive, the semantics and the engine change |
| P8 | Minimum id of 2 characters | **2 to 64** (`ok` is a valid id) | 3 would bar natural names like `ok`, `ir`, `sim` |
| P9 | Interpolation only in messages | `{...}` only in `mensagem_ao_cliente` and `notificar_whatsapp`; in the other texts it is an **error** (`FLX26`) | the agent reads `instrucao` as text; interpolating there would give the impression that the prompt is assembled by variable |
| P10 | Form of the call | `mensagem_ao_cliente`/`encaminhar` with the positional text; `notificar_whatsapp` with named `para`/`mensagem` | it follows the example of the PRD; if you prefer everything named, it is only the compiler accepting both forms when reading |
| P11 | `fim.resultado` | free text, written in the execution | if it becomes a closed enum (for metrics), it needs a list of results per flow |
| P12 | `campo.ajuda` | new argument, no effect in the service | it is a hint for the future UI; if you do not want a new field in the IR, it leaves now (before publishing) |
| P13 | Comments | `formatar` preserves them, generating from the IR loses them | the IR is structure, it keeps no comment; documented so that the author is not surprised |
| P14 | Maximum source | 32 KB (D1) | PRD §9 still carries `65536` in `max_fonte_bytes`; the PRD needs to change to 32,768 |
| P15 | Variables in the closed list | only `{etapa.campo}`, `{ficha.id}`, `{cliente.peer}` | if the operation asks for one, e.g. `{ficha.aberta_em}`, it enters as a new field (additive change) |

### 13.1 Closed in the implementation (FX-10)

Points that the implementation had to decide and that the maintainer accepted; they stay here so that the script author and the future UI do not trip over them:

| # | Subject | Decision | Where it appears |
|---|---|---|---|
| I1 | Argument value | **literal only** (text, number, boolean, `None`, list of literals or declaration call); a calculated expression gives `FLX06` | §4 |
| I2 | Form of the call | a single one per declaration, the one of the document: `campo`/`acao`/`fim`/`mensagem_ao_cliente`/`encaminhar`/combinators by position; `fluxo`/`etapa`/`decisao`/`gatilho`/`notificar_whatsapp` named. The other form gives `FLX12` | §4 |
| I3 | `for`/`if` at the top | refused by the parser and come out as `FLX03` (not as `FLX05`) | §10.1 |
| I4 | Assignment at the top | the parser lets it through; whoever refuses it is the compiler, with `FLX05` | §10.1 |
| I5 | Two `def`s with the same name | `FLX24` (the parser would only crash at load time) | §10.1 |
| I6 | Reserved variable prefix | `{ficha.*}` and `{cliente.*}` outside `ficha.id`/`cliente.peer` give `FLX25`, not `FLX59` | §10.1 |
| I7 | IR defaults | optional text comes out as `null` (not as `""`); lists `[]`; booleans `false`; `atores_acao` `["agente"]` | §8.2 |
| I8 | Order in the IR | `etapas`/`decisoes`/`defs` in the order of the script, `fins` in the order of the first appearance, fields in the order of the schema; the IR uses no map | §8.2 |
| I9 | Equality of `carregar` | compare the **canonical JSON** of the stored IR with the one of the recompilation: formatting does not count, value and order do | §8.2 |
| I10 | Divergence error | `DomainError::IrDivergente` in `poph-types` (`ir_divergente`, HTTP 409); the engine fails closed (`FLXR06`) | §10.3 |
| I11 | `FLX04` in practice | it only fires if the load exceeds a limit — with the valid shape, the top of the file executes nothing, so it is the safety net, not the common path | §3.4 |
| I12 | `FLX65` | first free code in the warning range: it is a **warning**, not an error, and it is only born over the IR | §10.2, §10.4 |
| I13 | Department matching | leading and trailing spaces and case do not count; accents count | §4.9, §10.4 |
| I14 | Scope of the revalidation | `validar(ir)` also covers `FLX16` (divergent end), `FLX19` (`funcao` without `def`, actor outside the step), `FLX21` (shape of the field in the rule), `FLX25`/`FLX59`/`FLX63` (message variable) and `FLX51` (step without an action), besides the graph, usage and cap codes: without that, an IR from outside would pass with a broken flow and a message coming out empty | §10.4 |
| I15 | Path of the evaluation | combinators in **native Rust** (IR, microseconds, without allocating a script value) and **only** `funcao("nome")` in Starlark: it is decision D2, now implemented (`poph_flows::rules`) | §6 |
| I16 | Non-preemptive deadline | the `def` and the script load run in their **own thread**, with the deadline plus a **25 ms** margin; if it is exceeded, `regra_limite` at once and the abandoned thread ends on its own. Without that, `"x" * 1000000000` inside a `def` would stall the turn for seconds | §6.3 |
| I17 | Depth of the rule | the evaluation stops at **32 levels** of nesting with `regra_invalida`, instead of blowing the native stack — only reachable with an IR written by hand | §6.1 |
| I18 | Number × text | text that is a number compares as a number; a non-numeric value gives **false** (warning `FLX60` on publication); a literal that is not a number is an **error** `regra_invalida` | §6.2 |
| I19 | Error codes | `regra_invalida` and `regra_limite` in `poph-types`, HTTP **400** (a defect of the published flow or the cost of the rule — fixing it is republishing, it is not the customer's request that is wrong); neither brings a process or turn down | §6.4 |
| I20 | Rule limits | ticks **10,000**, heap **1 MiB**, stack **128**, deadline **200 ms** — tighter than the load ones (1 s), because the rule runs on every decision of the service | §3.4, §6.3 |

### 13.2 What the PRD needs to change (warn the maintainer, do not edit the PRD)

1. §9: `fluxos.max_fonte_bytes` becomes **32768** (it was 65536), to match the maintainer's decision and §3.4 of this document.
2. §5: `while` and `**` do not exist in Starlark; the abuse example is `"x" * 1000000000` (the FX-01 spike already recorded that).
3. §5: the latency target per rule may drop from 200 µs to **20 µs p95** (measured 1.7 µs); the RAM one stays at **92.8 kB** per flow of 40 nodes.
4. §6.4: a cycle between decisions becomes a **publication error** (`FLX23`), not an execution failure.
5. §6.6-3: the warning list of the PRD is covered by `FLX51`–`FLX64`; none was left out.
6. §6.8: the message variables now apply only in `mensagem_ao_cliente` and `notificar_whatsapp` (`FLX26` in the other texts).
7. §7.3: the route names are closed in **FX-27** (the text says FX-25). The same error was already pointed out by the maintainer.

## 14. Status and what has not been tested

This is the final version of the language. The notes of each implementation step stayed in the history of the
repository; what was done and tested is in [`FLOWS.md`](FLOWS.md).

**Implemented and tested:**

- **Compiler (FX-10):** `poph_flows::compile` builds the IR and emits the diagnostics with line and column. The
  three examples compile to the golden IR in `tests/fluxos/ir/`. `poph_flows::load` refuses an IR that does not
  match the text (`ir_divergente`). Tests: `crates/poph-flows/tests/compiler.rs`.
- **Validator (FX-11):** `poph_flows::validar` revalidates an IR that did not come from the compiler, pointing at
  the node path; `resolver_departamentos` translates name into id (`FLX65`). Tests: `tests/validator.rs`.
- **Rules (FX-12):** combinators in native Rust and `def` in the frozen module, with a deadline. Tests:
  `tests/rules.rs` (one case per combinator and per error outcome, including `"x" * 1000000000`, recursion and
  loop).
- **Canonical form and diff (FX-16, FX-17):** `tests/formatter.rs`, `tests/diff.rs`.
- **Engine, effects and API:** described and proven in [`FLOWS.md`](FLOWS.md), with the tests cited in each section.

**Not tested, or pending:**

- A `def` that tries to change the data dictionary. It receives a copy, but there is no specific test for that.
- IR version against a previous case. There is no IR of a previous version; the additive rule is only tested with
  an unknown field being ignored on the read.
- Revalidation of the diagnostics `FLX13` (id format), `FLX20` (field type), `FLX24` (shape of `def`), `FLX64`
  (long text) and of the `notificar_whatsapp` check in the validator: they were marked as not checked in FX-11,
  and I did not recheck them in this revision.
- G9 with the real Jev: the quality of the choice and the cost in tokens depend on FX-37, which awaits
  authorisation.
- Compilation for ARM64 (check on VM3), which requires authorisation.
