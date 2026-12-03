# Exemplo 1 — o mais simples possível: duas etapas e dois fins, sem decisão.
# Serve para conferir a forma mínima de um fluxo válido.
flow(
    id = "agendar_visita",
    name = "Agendar visita",
    description = "Marca uma visita técnica no endereço do cliente.",
    start = "coleta",
    trigger = trigger(
        when = "O cliente quer marcar, remarcar ou cancelar uma visita técnica.",
        not_when = "Só quer saber preço ou prazo, sem pedir visita.",
        examples = ["queria agendar uma visita", "pode vir aqui amanhã?"],
    ),
)

step(
    id = "coleta",
    name = "Coletar dados",
    instruction = "Pergunte o endereço e o período preferido. Uma pergunta por vez.",
    fields = [
        field("endereco", "Endereço completo", kind = "texto", required = True),
        field("periodo", "Período", kind = "opcao", options = ["manhã", "tarde"], required = True),
    ],
    actions = [
        action("confirmar", "Dados completos", requires = ["endereco", "periodo"], goes_to = "confirmacao"),
        action("desistir", "Cliente desistiu", goes_to = end("desistencia", result = "Cliente desistiu")),
    ],
)

step(
    id = "confirmacao",
    name = "Confirmar visita",
    instruction = "Repita o endereço e o período combinados e peça a confirmação do cliente.",
    actions = [
        action("ok", "Visita combinada", goes_to = end("concluida", result = "Visita agendada")),
    ],
)
