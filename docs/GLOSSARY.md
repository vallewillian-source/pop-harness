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
| texto | text | traduz | poph-agent, console | 1949 |
| agente | agent | traduz | console, poph-agent | 1549 |
| conversa | conversation | traduz | poph-agent, poph-server | 1344 |
| estado | state | traduz | poph-flows, poph-jev | 1286 |
| nome | name | traduz | console, poph-agent | 943 |
| resultado | result | traduz | poph-store, poph-agent | 820 |
| fluxo | flow | traduz | poph-agent, poph-server | 722 |
| servidor | server | traduz | console, poph-server | 648 |
| saida | output | traduz | poph, poph-agent | 631 |
| tipo | kind | traduz | poph-store, poph-server | 622 |
| evento | event | traduz | console, poph-agent | 611 |
| mensagem | message | traduz | poph-agent, poph-store | 591 |
| turno | turn | traduz | poph-agent, console | 561 |
| motivo | reason | traduz | poph-agent, poph-jev | 519 |
| whatsapp | whatsapp | traduz | console, poph-server | 472 |
| chave | key | traduz | console, poph-server | 427 |
| gatilho | trigger | traduz | poph-agent, console | 390 |
| dados | data | traduz | console, poph-agent | 347 |
| integracao | integration | traduz | console, poph-server | 338 |
| ficha | case | traduz | poph-server, poph-agent | 307 |
| departamento | department | traduz | console, poph-agent | 303 |
| campo | field | traduz | console, poph-store | 294 |
| situacao | situation | traduz | console, poph-retention | 278 |
| versao | version | traduz | console, poph-server | 249 |
| canal | channel | traduz | poph-store, poph-server | 243 |
| decisao | decision | traduz | poph-jev, poph-agent | 218 |
| numero | number | traduz | console, poph-store | 218 |
| modelo | model | traduz | poph-agent, console | 204 |
| limites | limits | traduz | poph-flows, poph-server | 196 |
| de | of | traduz | poph-store, scripts | 194 |
| acao | action | traduz | poph-agent, poph-server | 191 |
| ator | actor | traduz | poph-store, poph-server | 178 |
| em | in | traduz | console, poph-store | 178 |
| resolve | resolves | traduz | poph, scripts | 178 |
| externo | external | traduz | poph-agent, poph-server | 176 |
| descricao | description | traduz | console, poph-agent | 162 |
| fim | end | traduz | poph-agent, poph-server | 162 |
| atual | current | traduz | poph-flows, poph-agent | 158 |
| configuracao | configuration | traduz | console, poph | 155 |
| fonte | source | traduz | poph-store, poph-server | 125 |
| instancia | instance | traduz | poph-server, poph-evolution | 124 |
| segredos | secrets | traduz | console, poph | 97 |
| nivel | level | traduz | poph, raiz | 92 |
| ordem | order | traduz | console, poph-rag | 81 |
| conversas | conversations | traduz | poph-server, poph-store | 75 |
| manifesto | manifest | traduz | console, poph-server | 75 |
| fluxos | flows | traduz | poph-agent, poph-jev | 66 |
| idempotencia | idempotency | traduz | poph-store, poph-server | 63 |
| campos | fields | traduz | poph-flows, console | 60 |
| anexos | attachments | traduz | poph-server, poph-agent | 57 |
| erro | error | traduz | poph-server, poph-store | 51 |
| etapa | step | traduz | poph-agent, poph-store | 51 |
| ultimo | last | traduz | poph-server, poph-store | 51 |
| registro | record | traduz | console, poph-server | 48 |
| execucao | execution | traduz | poph-store, poph-server | 47 |
| fechada | closed | traduz | poph-store, poph-server | 47 |
| tentativas | attempts | traduz | poph-server, poph-agent | 47 |
| para | for | traduz | console, poph-store | 44 |
| por | by | traduz | poph-store, poph-server | 39 |
| vazio | empty | traduz | poph-agent, console | 38 |
| formato | format | traduz | poph-store, poph-files | 37 |
| ao | to | traduz | poph-matrix, poph-server | 36 |
| criar | create | traduz | poph-agent, poph-server | 36 |
| globais | globals | traduz | poph-server, poph-types | 36 |
| definicao | definition | traduz | poph-store, poph-server | 32 |
| metadados | metadata | traduz | poph-files, poph-retention | 32 |
| rascunho | draft | traduz | poph-store, poph-server | 32 |
| desfecho | outcome | traduz | poph-agent, poph-server | 30 |
| revisao | revision | traduz | poph-store, poph-server | 30 |
| dias | days | traduz | poph-retention, poph-agent | 29 |
| espaco | space | traduz | console, poph-server | 29 |
| final | final | traduz | console, poph-matrix | 29 |
| instancias | instances | traduz | console | 28 |
| resolucoes | resolutions | traduz | poph-store, poph-server | 27 |
| tabelas | tables | traduz | console, poph-store | 26 |
| remetente | sender | traduz | console, poph-evolution | 24 |
| retencao | retention | traduz | console, poph-store | 23 |
| segredo | secret | traduz | console | 22 |
| listar | list | traduz | poph, poph-server | 20 |
| modo | mode | traduz | console | 19 |
| atualizar | update | traduz | console, poph | 18 |
| despedida | farewell | traduz | console | 17 |
| antes | before | traduz | console | 16 |
| depois | after | traduz | console | 16 |
| com | with | traduz | poph-store, poph-server | 15 |
| origem | origin | traduz | poph-store, console | 14 |
| tem | has | traduz | console | 14 |
| argumentos | arguments | traduz | console | 12 |
| proxima | next | traduz | poph-store, poph-server | 12 |
| tentativa | attempt | traduz | poph-store, poph-server | 12 |
| enviado | sent | traduz | poph-store, poph-agent | 11 |
| fichas | cases | traduz | poph-store, poph-server | 11 |
| situacoes | situations | traduz | console | 11 |
| arquivo | file | traduz | console | 10 |
| ativo | active | traduz | console, raiz | 10 |
| escolha | choice | traduz | console | 10 |
| mostrar | show | traduz | poph | 10 |
| configurado | configured | traduz | console | 9 |
| extrator | extractor | traduz | poph-files, scripts | 9 |
| mudou | changed | traduz | console | 9 |
| publicada | published | traduz | poph-store, poph-server | 9 |
| aberta | open | traduz | poph-store, poph-server | 8 |
| adicionadas | added | traduz | console | 8 |
| contem | contains | traduz | poph-files, poph-server | 8 |
| duracao | duration | traduz | console | 8 |
| finalizada | finalised | traduz | poph-store, poph-agent | 8 |
| preenchidos | filled | traduz | console | 8 |
| que | that | traduz | console | 8 |
| removidas | removed | traduz | console | 8 |
| trocaram | swapped | traduz | console | 8 |
| confianca | confidence | traduz | console, raiz | 7 |
| itens | items | traduz | console, poph | 7 |
| problemas | problems | traduz | console | 7 |
| rodada | round | traduz | console | 7 |
| desconectar | disconnect | traduz | poph-server, console | 6 |
| excluir | delete | traduz | poph | 6 |
| falha | failure | traduz | console, raiz | 6 |
| orientacao | guidance | traduz | raiz | 6 |
| resumo | summary | traduz | raiz | 6 |
| titulo | title | traduz | console | 6 |
| trechos | passages | traduz | console | 6 |
| decisoes | decisions | traduz | console | 5 |
| grupo | group | traduz | console | 5 |
| maior | bigger | traduz | poph-rag | 5 |
| preco | price | traduz | console | 5 |
| resposta | response | traduz | console | 5 |
| chamada | call | traduz | console | 4 |
| exemplos | examples | traduz | console | 4 |
| margem | margin | traduz | console | 4 |
| palavra | word | traduz | raiz | 4 |
| perguntas | questions | traduz | console | 4 |
| produto | product | traduz | console, raiz | 4 |
| reindexar | reindex | traduz | console, poph | 4 |
| segura | safe | traduz | console | 4 |
| agentes | agents | traduz | console | 3 |
| atualizadas | updated | traduz | console | 3 |
| centavos | cents | traduz | console | 3 |
| conteudo | content | traduz | console | 3 |
| da | of | traduz | poph-agent | 3 |
| decididas | decided | traduz | console | 3 |
| encaminhar | forward | traduz | poph-server | 3 |
| entrou | entered | traduz | poph-store, poph-server | 3 |
| ferramenta | tool | traduz | console | 3 |
| fila | queue | traduz | console | 3 |
| inseridas | inserted | traduz | console | 3 |
| linhas | lines | traduz | console | 3 |
| montagem | assembly | traduz | console | 3 |
| porta | port | traduz | scripts, raiz | 3 |
| primeiro | first | traduz | console | 3 |
| produtos | products | traduz | console | 3 |
| relevancia | relevance | traduz | console | 3 |
| rodadas | rounds | traduz | console | 3 |
| segundos | seconds | traduz | raiz | 3 |
| similaridade | similarity | traduz | console | 3 |
| simultaneos | simultaneous | traduz | raiz | 3 |
| vincular | link | traduz | poph | 3 |
| aviso | notice | traduz | console | 2 |
| categoria | category | traduz | console | 2 |
| condicoes | conditions | traduz | console | 2 |
| conhecimento | knowledge | traduz | console | 2 |
| entrada | entry | traduz | console | 2 |
| indice | index | traduz | console | 2 |
| indisponivel | unavailable | traduz | console | 2 |
| informado | informed | traduz | console | 2 |
| nao | not | traduz | console | 2 |
| ou | or | traduz | poph-flows | 2 |
| problema | problem | traduz | raiz | 2 |
| regra | rule | traduz | raiz | 2 |
| retentativas | retries | traduz | raiz | 2 |
| turnos | turns | traduz | raiz | 2 |
| unidade | unit | traduz | console | 2 |
| alterados | changed | traduz | console | 1 |
| ativa | active | traduz | raiz | 1 |
| atraso | delay | traduz | raiz | 1 |
| carrinho | cart | traduz | console | 1 |
| carrinhos | carts | traduz | console | 1 |
| contato | contact | traduz | raiz | 1 |
| criada | created | traduz | console | 1 |
| diretorio | directory | traduz | raiz | 1 |
| endereco | address | traduz | raiz | 1 |
| gerados | generated | traduz | console | 1 |
| gravados | stored | traduz | console | 1 |
| inalterados | unchanged | traduz | console | 1 |
| intervalo | interval | traduz | raiz | 1 |
| ligar | link | traduz | scripts | 1 |
| nomes | names | traduz | console | 1 |
| nos | us | traduz | raiz | 1 |
| novos | new | traduz | console | 1 |
| outro | other | traduz | raiz | 1 |
| provedor | provider | traduz | raiz | 1 |
| recusa | refusal | traduz | raiz | 1 |
| removido | removed | traduz | console | 1 |
| removidos | removed | traduz | console | 1 |
| revisoes | revisions | traduz | raiz | 1 |
| risco | risk | traduz | raiz | 1 |
| saltos | jumps | traduz | raiz | 1 |
| saude | health | traduz | raiz | 1 |
| segunda | second | traduz | console | 1 |
| sem | without | traduz | console | 1 |
| temperatura | temperature | traduz | raiz | 1 |
| validar | validate | traduz | scripts | 1 |
| False | — | congelado | linguagem de fluxos | - |
| None | — | congelado | linguagem de fluxos | - |
| True | — | congelado | linguagem de fluxos | - |
| abaixo | — | congelado | metrica poph_fluxos_g9_abaixo_do_limiar_total | - |
| abs | — | congelado | linguagem de fluxos | - |
| acertos | — | congelado | metrica poph_fluxos_cache_acertos_total | - |
| action | — | congelado | linguagem de fluxos | - |
| agentes | — | congelado | metrica poph_agentes_carregados | - |
| all | — | congelado | linguagem de fluxos | - |
| all_of | — | congelado | linguagem de fluxos | - |
| anexo | — | congelado | protocolo_plugin max_anexo_bytes | - |
| anexos | — | congelado | protocolo_plugin anexos | - |
| any | — | congelado | linguagem de fluxos | - |
| any_of | — | congelado | linguagem de fluxos | - |
| ao | — | congelado | variavel_ambiente POPH_FLUXOS_MAX_SALTOS_DECISAO; variavel_ambiente POPH_RETENCAO_DIAS | - |
| ativa | — | congelado | chave_toml handoff.orientacao_ativa | - |
| ativas | — | congelado | metrica poph_conversas_ativas | - |
| ativo | — | congelado | chave_toml fluxos.ativo; chave_toml jev.ativo | - |
| atraso | — | congelado | chave_toml turno.atraso_falha_modelo_ms | - |
| bool | — | congelado | linguagem de fluxos | - |
| cargas | — | congelado | metrica poph_fluxos_cache_cargas_total | - |
| chamadas | — | congelado | metrica poph_chamadas_evolution_total; metrica poph_chamadas_jev_total; metrica poph_chamadas_llm_total | - |
| chave | — | congelado | chave_toml llm.chave_env | - |
| com | — | congelado | backup com_conversas | - |
| confianca | — | congelado | chave_toml handoff.orientacao_confianca | - |
| configuracao | — | congelado | protocolo_plugin configuracao | - |
| contains | — | congelado | linguagem de fluxos | - |
| contato | — | congelado | chave_toml handoff.orientacao_ingestao_contato_produto | - |
| conversas | — | congelado | backup com_conversas; metrica poph_conversas_ativas | - |
| dados | — | congelado | chave_toml dados; chave_toml dados.diretorio; chave_toml fluxos.max_dados_bytes | - |
| decisao | — | congelado | chave_toml fluxos.max_saltos_decisao | - |
| decision | — | congelado | linguagem de fluxos | - |
| descricao | — | congelado | coluna descricao | - |
| dias | — | congelado | chave_toml retencao.dias | - |
| dict | — | congelado | linguagem de fluxos | - |
| different | — | congelado | linguagem de fluxos | - |
| diretorio | — | congelado | chave_toml dados.diretorio | - |
| efeitos | — | congelado | metrica poph_fluxos_efeitos_enviados_total; metrica poph_fluxos_efeitos_falhas_total; metrica poph_fluxos_efeitos_pendentes_total | - |
| em | — | congelado | backup exportado_em; metrica poph_fluxos_cache_em_uso_poupadas_total; metrica poph_fluxos_revisoes_em_cache; e mais 3 | - |
| empty | — | congelado | linguagem de fluxos | - |
| end | — | congelado | linguagem de fluxos | - |
| endereco | — | congelado | chave_toml servidor.endereco | - |
| enumerate | — | congelado | linguagem de fluxos | - |
| enviados | — | congelado | metrica poph_fluxos_efeitos_enviados_total | - |
| equal | — | congelado | linguagem de fluxos | - |
| erros | — | congelado | metrica poph_erros_evolution_total; metrica poph_erros_jev_total; metrica poph_erros_llm_total; e mais 2 | - |
| esperas | — | congelado | metrica poph_fluxos_cache_esperas_total | - |
| etapa | — | congelado | metrica poph_latencia_etapa_segundos | - |
| evento | — | congelado | protocolo_plugin evento | - |
| execucoes | — | congelado | metrica poph_fluxos_execucoes_abandonadas_total; metrica poph_fluxos_execucoes_concluidas_total; metrica poph_fluxos_execucoes_falhas_total; e mais 1 | - |
| expulsoes | — | congelado | metrica poph_fluxos_expulsoes_total | - |
| externo | — | congelado | protocolo_plugin id_externo | - |
| extrator | — | congelado | binario poph-extrator | - |
| falha | — | congelado | chave_toml turno.atraso_falha_modelo_ms; chave_toml turno.tentativas_falha_modelo | - |
| falhas | — | congelado | metrica poph_fluxos_efeitos_falhas_total; metrica poph_fluxos_execucoes_falhas_total | - |
| fichas | — | congelado | backup fichas | - |
| field | — | congelado | linguagem de fluxos | - |
| fila | — | congelado | metrica poph_fila_saida; metrica poph_fila_turnos | - |
| float | — | congelado | linguagem de fluxos | - |
| flow | — | congelado | linguagem de fluxos | - |
| fluxos | — | congelado | backup fluxos; chave_toml fluxos; chave_toml fluxos.ativo; e mais 30 | - |
| fonte | — | congelado | chave_toml fluxos.max_fonte_bytes; coluna fonte | - |
| formato | — | congelado | backup formato; backup versao_formato; chave_toml log.formato | - |
| forward | — | congelado | linguagem de fluxos | - |
| function | — | congelado | linguagem de fluxos | - |
| globais | — | congelado | chave_toml admin.tokens_globais | - |
| greater | — | congelado | linguagem de fluxos | - |
| instancia | — | congelado | protocolo_plugin instancia | - |
| int | — | congelado | linguagem de fluxos | - |
| integracao | — | congelado | protocolo_plugin integracao | - |
| intervalo | — | congelado | chave_toml turno.intervalo_despacho_ms | - |
| ja | — | congelado | variavel_ambiente POPH_EVO_SEGREDO_LOJA | - |
| latencia | — | congelado | metrica poph_latencia_etapa_segundos | - |
| len | — | congelado | linguagem de fluxos | - |
| less | — | congelado | linguagem de fluxos | - |
| limiar | — | congelado | metrica poph_fluxos_g9_abaixo_do_limiar_total | - |
| limites | — | congelado | chave_toml limites; chave_toml limites.taxa_por_org_por_minuto; chave_toml limites.turnos_simultaneos; e mais 2 | - |
| list | — | congelado | linguagem de fluxos | - |
| manifesto | — | congelado | protocolo_plugin manifesto | - |
| max | — | congelado | linguagem de fluxos | - |
| memoria | — | congelado | metrica poph_memoria_processo_bytes | - |
| mensagem | — | congelado | chave_toml handoff.mensagem_automatica | - |
| message_to_customer | — | congelado | linguagem de fluxos | - |
| metadados | — | congelado | protocolo_plugin metadados | - |
| min | — | congelado | linguagem de fluxos | - |
| modelo | — | congelado | chave_toml jev.modelo; chave_toml llm.modelo; chave_toml llm.recusa_turno_modelo; e mais 2 | - |
| nao | — | congelado | metrica poph_fluxos_cache_nao_cacheadas_total | - |
| nenhum | — | congelado | metrica poph_fluxos_g9_nenhum_total | - |
| nivel | — | congelado | chave_toml log.nivel | - |
| nome | — | congelado | coluna nome; protocolo_plugin nome | - |
| nos | — | congelado | chave_toml fluxos.max_nos | - |
| not_ | — | congelado | linguagem de fluxos | - |
| notify_whatsapp | — | congelado | linguagem de fluxos | - |
| orientacao | — | congelado | chave_toml handoff.orientacao_animal_peconhento; chave_toml handoff.orientacao_ativa; chave_toml handoff.orientacao_confianca; e mais 3 | - |
| origem | — | congelado | backup org_origem | - |
| outro | — | congelado | chave_toml handoff.orientacao_outro_risco_saude | - |
| pendentes | — | congelado | metrica poph_fluxos_efeitos_pendentes_total | - |
| por | — | congelado | chave_toml fluxos.max_fluxos_por_org; chave_toml limites.taxa_por_org_por_minuto; chave_toml limites.turnos_simultaneos_por_org | - |
| porta | — | congelado | chave_toml servidor.porta | - |
| poupadas | — | congelado | metrica poph_fluxos_cache_em_uso_poupadas_total | - |
| processo | — | congelado | metrica poph_memoria_processo_bytes | - |
| produto | — | congelado | chave_toml handoff.orientacao_ingestao_contato_produto | - |
| provedor | — | congelado | chave_toml llm.provedor | - |
| range | — | congelado | linguagem de fluxos | - |
| recusa | — | congelado | chave_toml llm.recusa_turno_modelo | - |
| regra | — | congelado | chave_toml fluxos.max_heap_regra; chave_toml fluxos.max_ticks_regra; metrica poph_fluxos_erros_regra_total | - |
| remetente | — | congelado | protocolo_plugin remetente | - |
| resultado | — | congelado | coluna resultado | - |
| retencao | — | congelado | chave_toml retencao; chave_toml retencao.dias | - |
| retentativas | — | congelado | chave_toml jev.retentativas; chave_toml llm.retentativas | - |
| reversed | — | congelado | linguagem de fluxos | - |
| revisoes | — | congelado | chave_toml fluxos.cache_revisoes_mb; metrica poph_fluxos_revisoes_em_cache; metrica poph_fluxos_revisoes_em_uso | - |
| risco | — | congelado | chave_toml handoff.orientacao_outro_risco_saude | - |
| saida | — | congelado | chave_toml llm.max_tokens_saida; metrica poph_fila_saida | - |
| saltos | — | congelado | chave_toml fluxos.max_saltos_decisao | - |
| saude | — | congelado | chave_toml handoff.orientacao_outro_risco_saude | - |
| segredos | — | congelado | protocolo_plugin segredos | - |
| segundos | — | congelado | chave_toml handoff.orientacao_timeout_segundos; chave_toml jev.timeout_segundos; chave_toml llm.timeout_segundos; e mais 1 | - |
| servidor | — | congelado | chave_toml servidor; chave_toml servidor.endereco; chave_toml servidor.porta | - |
| simultaneos | — | congelado | chave_toml limites.turnos_simultaneos; chave_toml limites.turnos_simultaneos_por_org; chave_toml llm.simultaneos | - |
| sorted | — | congelado | linguagem de fluxos | - |
| step | — | congelado | linguagem de fluxos | - |
| str | — | congelado | linguagem de fluxos | - |
| sync_calendar | — | congelado | linguagem de fluxos | - |
| tabelas | — | congelado | backup tabelas | - |
| temperatura | — | congelado | chave_toml llm.temperatura | - |
| tentativas | — | congelado | chave_toml turno.tentativas_falha_modelo | - |
| texto | — | congelado | protocolo_plugin max_texto_bytes; protocolo_plugin texto | - |
| tipo | — | congelado | coluna tipo; protocolo_plugin tipo | - |
| tipos | — | congelado | protocolo_plugin tipos_aceitos | - |
| trigger | — | congelado | linguagem de fluxos | - |
| tuple | — | congelado | linguagem de fluxos | - |
| turno | — | congelado | chave_toml llm.recusa_turno_modelo; chave_toml turno; chave_toml turno.atraso_falha_modelo_ms; e mais 2 | - |
| turnos | — | congelado | chave_toml limites.turnos_simultaneos; chave_toml limites.turnos_simultaneos_por_org; metrica poph_fila_turnos | - |
| uso | — | congelado | metrica poph_fluxos_cache_em_uso_poupadas_total; metrica poph_fluxos_revisoes_em_uso | - |
| versao | — | congelado | backup versao_formato; coluna schema_versao; protocolo_plugin versao | - |
| whatsapp | — | congelado | operation_id whatsapp_disconnect; operation_id whatsapp_qrcode; operation_id whatsapp_state; e mais 3 | - |
| zip | — | congelado | linguagem de fluxos | - |
<!-- glossario:tabela:fim -->
