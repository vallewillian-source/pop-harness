# Exemplo 2 — decisão nas duas formas: combinador declarativo e função `def`.
# A etapa "classificar" não é uma etapa: é uma decisão. Ela lê os dados já
# registrados e segue para uma etapa ou para um fim.
flow(
    id = "triagem_suporte",
    name = "Triagem de suporte",
    description = "Descobre o problema, classifica a urgência e encaminha o atendimento.",
    start = "relato",
    trigger = trigger(
        when = "O cliente relata um problema técnico e precisa de ajuda para resolver.",
        not_when = "O cliente quer comprar, agendar visita ou falar de cobrança.",
        examples = ["meu sistema não abre", "deu erro ao emitir a nota"],
    ),
)

step(
    id = "relato",
    name = "Ouvir o relato",
    instruction = "Peça o que aconteceu e se o trabalho está parado agora. Uma pergunta por vez.",
    fields = [
        field("resumo", "O que aconteceu", kind = "texto", required = True),
        field("afeta_agora", "Está parado agora?", kind = "opcao", options = ["sim", "nao"], required = True),
    ],
    actions = [
        action("registrado", "Relato registrado", requires = ["resumo", "afeta_agora"], goes_to = "classificar"),
        action("nao_e_suporte", "Não é suporte", goes_to = end("fora_de_escopo", result = "Fora do suporte")),
    ],
)

decision(
    id = "classificar",
    condition = all_of(
        equal("relato.afeta_agora", "sim"),
        function("problema_grave"),
    ),
    then = "urgente",
    otherwise = "normal",
)

step(
    id = "urgente",
    name = "Atendimento urgente",
    instruction = "Avise que o time foi acionado e que respondemos em até 30 minutos.",
    actions = [
        action("encaminhado", "Encaminhado ao time", goes_to = end("concluido_urgente", result = "Urgente")),
    ],
)

step(
    id = "normal",
    name = "Fila normal",
    instruction = "Informe o prazo de um dia útil e registre o contato do cliente.",
    actions = [
        action("encaminhado", "Encaminhado ao time", goes_to = end("concluido_normal", result = "Normal")),
    ],
)

def problema_grave(dados):
    # Regra avançada: recebe os dados do fluxo e devolve True ou False.
    # Só lê o que está na ficha; não tem relógio, rede, arquivo nem aleatório.
    resumo = dados.get("relato", {}).get("resumo", "").lower()
    for palavra in ["parado", "não abre", "nao abre", "perdi", "urgente"]:
        if palavra in resumo:
            return True
    return len(resumo) > 200
