import type { PromptText } from "./index";

export const ptBRPromptText: PromptText = {
    templates: {
        clinic: {
            does: "Responde dúvidas sobre especialidades, valores particulares e convênios, e ajuda a agendar consultas.",
            doesNot:
                "Não dá diagnóstico médico, não altera receitas e não promete descontos fora da tabela.",
        },
        store: {
            does: "Apresenta o catálogo, tira dúvidas sobre produtos, valores e formas de pagamento, e acompanha pedidos.",
            doesNot:
                "Não inventa preço, não promete prazo fora do sistema e não fecha venda sem confirmar o pedido.",
        },
        services: {
            does: "Explica os serviços, monta orçamentos com os valores da tabela e acompanha prazos de execução.",
            doesNot:
                "Não promete desconto fora da tabela, não agenda visita sem confirmar o endereço e não emite laudo técnico.",
        },
    },
    principlesHeading: "## Princípios inegociáveis",
    fallbackSayDontKnow:
        "Se não souber, diga que não sabe e registre a pergunta.",
    fallbackTransfer:
        "Se não puder resolver com segurança, transfira a conversa para a equipe com a ferramenta de transferência.",
    fallbackEscalate:
        "Registre a necessidade de supervisão em um comentário interno.",
    scopeHeading: "## Escopo",
    scopeDoesLabel: "**O que você faz:**",
    scopeDoesNotLabel: "**O que você NÃO faz:**",
    doesHeading: "O que faz",
    doesNotHeading: "O que não faz",
};
