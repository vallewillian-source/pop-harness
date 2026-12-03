# Glossary: Portuguese terms and their English names

Most of the technical documentation in this folder is still written in Portuguese, and so is part of the code
(tables, CLI commands, crate names). The English documentation (`README.md`, `CONTRIBUTING.md`,
`ROADMAP.md`, `AGENTS.md`, `CHANGELOG.md`) uses the English names below. Published names are **not** renamed: a
*Case* is stored in the `cases` table and listed with `poph case`.

| English (use in English text) | Portuguese (docs and code) | What it is |
|---|---|---|
| **Case** | **Ficha** | The record opened with each conversation. It accumulates messages, turns, flow executions and events, and closes with the conversation. A new customer message after the close opens another conversation and another Case. A closed Case never changes. |
| Flow | Fluxo | A plain-text Starlark script, owned by an org, with immutable revisions. An agent can only start flows that were granted to it. |
| Flow revision | Revisão de fluxo | One published, immutable version of a flow. |
| Flow execution | Execução de fluxo | One run of a flow revision inside a Case. |
| Turn | Turno | One cycle from an incoming customer message to the reply (see `docs/TURN.md`). |
| Org | Org / organização | A tenant. Data and settings never cross orgs. |
| Handoff | Transferência para humano | Passing a conversation to a person, through Matrix/Element. |
| Knowledge base | Base de conhecimento | Documents an agent searches before answering. |

When you write English text about a Case, use *Case*, not *Ficha*, *ticket* or *file*. When you point at a table,
route, command or file name, keep the Portuguese identifier in code formatting (`cases`, `poph case`,
`crates/poph-store/src/repos/cases.rs`).

## Identifier terms: Portuguese to English

The table below is the single source for the identifier refactor: the rename tool (RF-09) reads the
left column and the name gate (RF-05) derives its dictionary from it. It is **measured**, not
invented: `scripts/glossary-terms.py --medir` counts every term split out of an identifier in the
code, ignoring strings and comments, and the table lists the Portuguese terms found that way with
their current count.

Two decisions per term:

- **`traduz`** — the term names code (a type, function, field, variant, constant, module, CSS class,
  test name). Its English form is the one to use when the module is renamed.
- **`congelado`** — the term appears inside a **published name**, which does not change: the 41
  words of the flow language, table/column/index/trigger names, routes, `operationId`s, JSON fields,
  `poph.toml` keys, CLI commands and flags, environment variables, `poph_*` metrics, plugin protocol
  terms and backup format keys. Also frozen is the Rust function that registers a flow word: it gets
  an English name and the explicit registration name (`GlobalsBuilder::set("fluxo", …)`).

A term with both roles has two rows — `mensagem` is renamed in code, `mensagem_ao_cliente` is not.
The `onde` column says where the term occurs in code (top source areas) or which published names
carry it; `ocorrências` is the measured count, `-` for frozen names, which are not counted.

Regenerate with `python3 scripts/glossary-terms.py --gerar`; check with `--validar` (the same command
`scripts/ci.sh` runs). Add a missing term to `scripts/glossary-map.txt`, one `português<TAB>inglês`
per line. Terms below the current cut-off are listed by `--medir --candidatos` for the next round.

<!-- glossario:tabela:inicio -->
| termo_pt | termo_en | decisão | onde | ocorrências |
| --- | --- | --- | --- | --- |
| texto | text | traduz | poph-agent, poph-server | 1660 |
| conversa | conversation | traduz | poph-agent, poph-server | 1275 |
| estado | state | traduz | poph-flows, poph-jev | 1071 |
| agente | agent | traduz | poph-agent, poph-server | 1042 |
| resultado | result | traduz | poph-store, poph-agent | 797 |
| fluxo | flow | traduz | poph-agent, poph-server | 716 |
| nome | name | traduz | poph-agent, poph-server | 598 |
| saida | output | traduz | poph, poph-agent | 594 |
| tipo | kind | traduz | poph-store, poph-server | 509 |
| mensagem | message | traduz | poph-agent, poph-store | 480 |
| whatsapp | whatsapp | traduz | console, poph-server | 472 |
| motivo | reason | traduz | poph-agent, poph-jev | 449 |
| turno | turn | traduz | poph-agent, poph-server | 447 |
| gatilho | trigger | traduz | poph-agent, poph-types | 338 |
| chave | key | traduz | poph-server, poph-agent | 324 |
| ficha | case | traduz | poph-server, poph-agent | 304 |
| servidor | server | traduz | poph-server, poph-core | 265 |
| evento | event | traduz | poph-agent, poph-store | 260 |
| canal | channel | traduz | poph-store, poph-server | 243 |
| dados | data | traduz | poph-agent, poph-server | 225 |
| decisao | decision | traduz | poph-jev, poph-agent | 199 |
| limites | limits | traduz | poph-flows, poph-server | 195 |
| acao | action | traduz | poph-agent, poph-server | 181 |
| departamento | department | traduz | poph-agent, poph-store | 180 |
| ator | actor | traduz | poph-store, poph-server | 178 |
| resolve | resolves | traduz | poph, scripts | 178 |
| em | in | traduz | console, poph-store | 176 |
| de | of | traduz | poph-store, scripts | 174 |
| externo | external | traduz | poph-server, poph-agent | 174 |
| modelo | model | traduz | poph-agent, poph-rag | 174 |
| integracao | integration | traduz | poph-server, poph-agent | 170 |
| atual | current | traduz | poph-flows, poph-agent | 158 |
| versao | version | traduz | poph-server, poph-agent | 157 |
| fim | end | traduz | poph-agent, poph-server | 143 |
| numero | number | traduz | poph-store, poph-flows | 128 |
| fonte | source | traduz | poph-store, poph-server | 124 |
| instancia | instance | traduz | poph-server, poph-evolution | 108 |
| nivel | level | traduz | poph | 91 |
| situacao | situation | traduz | poph-retention, poph-agent | 87 |
| configuracao | configuration | traduz | poph, poph-store | 83 |
| conversas | conversations | traduz | poph-server, poph-store | 74 |
| descricao | description | traduz | poph-agent, poph-store | 67 |
| fluxos | flows | traduz | poph-agent, poph-jev | 64 |
| idempotencia | idempotency | traduz | poph-store, poph-server | 63 |
| campo | field | traduz | poph-store, poph-server | 58 |
| anexos | attachments | traduz | poph-server, poph-agent | 57 |
| ordem | order | traduz | poph-rag, poph-store | 53 |
| erro | error | traduz | poph-server, poph-store | 51 |
| ultimo | last | traduz | poph-server, poph-store | 51 |
| campos | fields | traduz | poph-flows, poph-server | 47 |
| execucao | execution | traduz | poph-store, poph-server | 47 |
| fechada | closed | traduz | poph-store, poph-server | 47 |
| etapa | step | traduz | poph-agent, poph-store | 43 |
| segredos | secrets | traduz | poph, poph-store | 43 |
| ao | to | traduz | poph-matrix, poph-server | 36 |
| globais | globals | traduz | poph-server, poph-types | 35 |
| tentativas | attempts | traduz | poph-server, poph-agent | 35 |
| criar | create | traduz | poph-agent, poph-server | 32 |
| definicao | definition | traduz | poph-store, poph-server | 32 |
| metadados | metadata | traduz | poph-files, poph-retention | 32 |
| por | by | traduz | poph-store, poph-server | 32 |
| rascunho | draft | traduz | poph-store, poph-server | 32 |
| desfecho | outcome | traduz | poph-agent, poph-server | 30 |
| formato | format | traduz | poph-store, poph-files | 30 |
| vazio | empty | traduz | poph-agent, poph-jev | 30 |
| final | final | traduz | console, poph-matrix | 29 |
| registro | record | traduz | console, poph-server | 29 |
| revisao | revision | traduz | poph-store, poph-server | 29 |
| dias | days | traduz | poph-retention, poph-agent | 28 |
| resolucoes | resolutions | traduz | poph-store, poph-server | 27 |
| listar | list | traduz | poph, poph-server | 20 |
| manifesto | manifest | traduz | poph-server | 16 |
| com | with | traduz | poph-store, poph-server | 14 |
| proxima | next | traduz | poph-store, poph-server | 12 |
| tentativa | attempt | traduz | poph-store, poph-server | 12 |
| enviado | sent | traduz | poph-store, poph-agent | 11 |
| espaco | space | traduz | poph-server, scripts | 11 |
| fichas | cases | traduz | poph-store, poph-server | 11 |
| para | for | traduz | poph-store, poph-server | 11 |
| situacoes | situations | traduz | console | 11 |
| mostrar | show | traduz | poph | 10 |
| origem | origin | traduz | poph-store | 10 |
| despedida | farewell | traduz | console | 9 |
| extrator | extractor | traduz | poph-files, scripts | 9 |
| publicada | published | traduz | poph-store, poph-server | 9 |
| retencao | retention | traduz | poph-store, poph-retention | 9 |
| tabelas | tables | traduz | poph-store, poph-server | 9 |
| aberta | open | traduz | poph-store, poph-server | 8 |
| atualizar | update | traduz | poph, poph-agent | 8 |
| contem | contains | traduz | poph-files, poph-server | 8 |
| finalizada | finalised | traduz | poph-store, poph-agent | 8 |
| remetente | sender | traduz | poph-evolution, poph-agent | 8 |
| excluir | delete | traduz | poph | 6 |
| resumo | summary | traduz | raiz | 6 |
| maior | bigger | traduz | poph-rag | 5 |
| desconectar | disconnect | traduz | poph-server, poph-evolution | 4 |
| exemplos | examples | traduz | console | 4 |
| palavra | word | traduz | raiz | 4 |
| da | of | traduz | poph-agent | 3 |
| encaminhar | forward | traduz | poph-server | 3 |
| entrou | entered | traduz | poph-store, poph-server | 3 |
| resposta | response | traduz | console | 3 |
| vincular | link | traduz | poph | 3 |
| grupo | group | traduz | console | 2 |
| indice | index | traduz | console | 2 |
| itens | items | traduz | poph | 2 |
| ou | or | traduz | poph-flows | 2 |
| porta | port | traduz | scripts | 2 |
| problema | problem | traduz | raiz | 2 |
| reindexar | reindex | traduz | poph | 2 |
| segura | safe | traduz | console | 2 |
| ligar | link | traduz | scripts | 1 |
| validar | validate | traduz | scripts | 1 |
| False | — | congelado | linguagem de fluxos | - |
| None | — | congelado | linguagem de fluxos | - |
| True | — | congelado | linguagem de fluxos | - |
| abs | — | congelado | linguagem de fluxos | - |
| action | — | congelado | linguagem de fluxos | - |
| all | — | congelado | linguagem de fluxos | - |
| all_of | — | congelado | linguagem de fluxos | - |
| anexo | — | congelado | protocolo_plugin max_anexo_bytes | - |
| anexos | — | congelado | protocolo_plugin anexos | - |
| any | — | congelado | linguagem de fluxos | - |
| any_of | — | congelado | linguagem de fluxos | - |
| ao | — | congelado | variavel_ambiente POPH_FLUXOS_MAX_SALTOS_DECISAO; variavel_ambiente POPH_RETENCAO_DIAS | - |
| bool | — | congelado | linguagem de fluxos | - |
| com | — | congelado | backup com_conversas | - |
| configuracao | — | congelado | protocolo_plugin configuracao | - |
| contains | — | congelado | linguagem de fluxos | - |
| conversas | — | congelado | backup com_conversas | - |
| decision | — | congelado | linguagem de fluxos | - |
| descricao | — | congelado | coluna descricao | - |
| dict | — | congelado | linguagem de fluxos | - |
| different | — | congelado | linguagem de fluxos | - |
| em | — | congelado | backup exportado_em; protocolo_plugin ocorrido_em | - |
| empty | — | congelado | linguagem de fluxos | - |
| end | — | congelado | linguagem de fluxos | - |
| enumerate | — | congelado | linguagem de fluxos | - |
| equal | — | congelado | linguagem de fluxos | - |
| evento | — | congelado | protocolo_plugin evento | - |
| externo | — | congelado | protocolo_plugin id_externo | - |
| extrator | — | congelado | binario poph-extrator | - |
| fichas | — | congelado | backup fichas | - |
| field | — | congelado | linguagem de fluxos | - |
| float | — | congelado | linguagem de fluxos | - |
| flow | — | congelado | linguagem de fluxos | - |
| fluxos | — | congelado | backup fluxos | - |
| fonte | — | congelado | coluna fonte | - |
| formato | — | congelado | backup formato; backup versao_formato | - |
| forward | — | congelado | linguagem de fluxos | - |
| function | — | congelado | linguagem de fluxos | - |
| greater | — | congelado | linguagem de fluxos | - |
| instancia | — | congelado | protocolo_plugin instancia | - |
| int | — | congelado | linguagem de fluxos | - |
| integracao | — | congelado | protocolo_plugin integracao | - |
| ja | — | congelado | variavel_ambiente POPH_EVO_SEGREDO_LOJA | - |
| len | — | congelado | linguagem de fluxos | - |
| less | — | congelado | linguagem de fluxos | - |
| limites | — | congelado | protocolo_plugin limites | - |
| list | — | congelado | linguagem de fluxos | - |
| manifesto | — | congelado | protocolo_plugin manifesto | - |
| max | — | congelado | linguagem de fluxos | - |
| message_to_customer | — | congelado | linguagem de fluxos | - |
| metadados | — | congelado | protocolo_plugin metadados | - |
| min | — | congelado | linguagem de fluxos | - |
| nome | — | congelado | coluna nome; protocolo_plugin nome | - |
| not_ | — | congelado | linguagem de fluxos | - |
| notify_whatsapp | — | congelado | linguagem de fluxos | - |
| origem | — | congelado | backup org_origem | - |
| range | — | congelado | linguagem de fluxos | - |
| remetente | — | congelado | protocolo_plugin remetente | - |
| resultado | — | congelado | coluna resultado | - |
| reversed | — | congelado | linguagem de fluxos | - |
| segredos | — | congelado | protocolo_plugin segredos | - |
| sorted | — | congelado | linguagem de fluxos | - |
| step | — | congelado | linguagem de fluxos | - |
| str | — | congelado | linguagem de fluxos | - |
| sync_calendar | — | congelado | linguagem de fluxos | - |
| tabelas | — | congelado | backup tabelas | - |
| texto | — | congelado | protocolo_plugin max_texto_bytes; protocolo_plugin texto | - |
| tipo | — | congelado | coluna tipo; protocolo_plugin tipo | - |
| tipos | — | congelado | protocolo_plugin tipos_aceitos | - |
| trigger | — | congelado | linguagem de fluxos | - |
| tuple | — | congelado | linguagem de fluxos | - |
| versao | — | congelado | backup versao_formato; coluna schema_versao; protocolo_plugin versao | - |
| whatsapp | — | congelado | operation_id whatsapp_disconnect; operation_id whatsapp_qrcode; operation_id whatsapp_state; e mais 3 | - |
| zip | — | congelado | linguagem de fluxos | - |
<!-- glossario:tabela:fim -->
