export const login = {
    title: "Console do POP Harness",
    subtitle: "Acesso com e-mail e senha ou por token. Uso interno.",
    expiredTitle: "Sessão encerrada",
    expiredBody: "Esta sessão não é mais aceita pela instância.",
    offlineTitle: "Sem conexão",
    invalidCredentials: "E-mail ou senha incorretos.",
    forbidden: "Sua conta não tem acesso a esta instância. Fale com a operação.",
    invalidToken:
        "Token inválido ou revogado. Confira com a equipe de operação ou gere outro com `poph token`.",
    unreachableInstance:
        "Não foi possível alcançar a instância em {origin}. Verifique se o processo `poph serve` está em execução.",
    unexpectedError: "Falha inesperada ao entrar. Tente de novo.",
    externalLoginAction: "Continuar no login externo",
    externalLoginFailed:
        "O login externo não devolveu uma sessão válida. Entre novamente.",
    emailLabel: "E-mail",
    emailPlaceholder: "voce@empresa.com",
    passwordLabel: "Senha",
    passwordPlaceholder: "Sua senha",
    showPassword: "Mostrar senha",
    hidePassword: "Ocultar senha",
    humanSessionNotice:
        "O token de acesso fica só na memória desta aba; a sessão é renovada pelo cookie de refresh enquanto ele for válido.",
    roleNotice:
        "O que aparece no Console segue o seu papel: leitura, escrita ou administração.",
    useToken: "Entrar com um token de acesso",
    usePassword: "Entrar com e-mail e senha",
    tokenLabel: "Token de acesso",
    tokenHint:
        "Token administrativo gerado com `poph token` ou definido em [admin].global_tokens, ou o token de identidade externa emitido pela instância.",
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
    emptyEmail: "informe o e-mail",
    emptyPassword: "informe a senha",
} as const satisfies Record<string, string>;
