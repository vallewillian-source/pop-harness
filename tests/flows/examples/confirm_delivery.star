# Exemplo 3 — efeitos: mensagem ao cliente, notificação para a equipe e
# encaminhamento para outro departamento. O primeiro fim encerra o atendimento;
# o segundo só conclui o fluxo e deixa a conversa com o departamento de destino.
flow(
    id = "confirmar_entrega",
    name = "Confirmar entrega",
    description = "Confirma a entrega de um pedido e encerra o atendimento.",
    start = "identificacao",
    trigger = trigger(
        when = "O cliente pergunta onde está o pedido ou quer confirmar a entrega.",
        not_when = "O cliente quer trocar, devolver ou comprar outro produto.",
        examples = ["meu pedido chegou?", "quando chega a entrega do pedido 1234?"],
    ),
)

step(
    id = "identificacao",
    name = "Identificar o pedido",
    instruction = "Peça o número do pedido e confirme que é esse o atendimento.",
    fields = [
        field("pedido", "Número do pedido", kind = "texto", required = True),
    ],
    actions = [
        action("localizado", "Pedido localizado", requires = ["pedido"], goes_to = "confirmacao"),
    ],
)

step(
    id = "confirmacao",
    name = "Confirmar a entrega",
    instruction = "Pergunte se a entrega foi recebida. Não prometa prazo novo.",
    fields = [
        field("recebido", "Entrega recebida", kind = "opcao", options = ["sim", "nao"], required = True),
    ],
    on_enter = [
        message_to_customer("Vou confirmar a entrega do pedido {identificacao.pedido} com você."),
    ],
    actions = [
        action(
            "confirmada",
            "Entrega confirmada",
            requires = ["recebido"],
            goes_to = end("concluido", result = "Entrega confirmada", ends_service = True),
            effects = [
                notify_whatsapp(
                    to = "5521999990000",
                    message = "Pedido {identificacao.pedido} entregue (ficha {case.id}).",
                ),
            ],
        ),
        action("nao_recebida", "Cliente não recebeu", requires = ["recebido"], goes_to = "extravio"),
    ],
)

step(
    id = "extravio",
    name = "Registrar extravio",
    instruction = "Anote o que o cliente disse e avise que a logística vai investigar.",
    actions = [
        action(
            "registrado",
            "Extravio registrado",
            goes_to = end("extravio_registrado", result = "Extravio registrado"),
            effects = [forward("Logística")],
        ),
    ],
)
