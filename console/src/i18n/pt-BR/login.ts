export const login = {
    title: "Console do POP Harness",
    subtitle: "Acesso por token administrativo ou por token de identidade externa. Uso interno.",
    expiredTitle: "Sessão encerrada",
    expiredBody: "O token desta sessão não é mais aceito pela instância.",
    offlineTitle: "Sem conexão",
    invalidToken:
        "Token inválido ou revogado. Confira com a equipe de operação ou gere outro com `poph token`.",
    unreachableInstance:
        "Não foi possível alcançar a instância em {origin}. Verifique se o processo `poph serve` está em execução.",
    unexpectedError: "Falha inesperada ao entrar. Tente de novo.",
    tokenLabel: "Token de acesso",
    tokenHint:
        "Token administrativo gerado com `poph token` ou definido em [admin].tokens_globais, ou o token de identidade externa emitido pela instância.",
    tokenPlaceholder: "pophg_…, poph_… ou token de identidade externa",
    showToken: "Mostrar token",
    hideToken: "Ocultar token",
    instanceLabel: "Instância",
    submit: "Entrar no Console",
    sessionNotice:
        "O token fica só na memória desta aba e no armazenamento de sessão do navegador: fechar a aba encerra o acesso. Nada é gravado de forma permanente.",
    scopeNotice:
        "Escopo é definido pelo token: global enxerga todas as organizações, de organização enxerga só a própria. Token de identidade externa segue as organizações devolvidas pela instância.",
    emptyToken: "informe o token de acesso",
} as const satisfies Record<string, string>;
