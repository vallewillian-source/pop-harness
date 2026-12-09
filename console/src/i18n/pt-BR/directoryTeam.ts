export const directoryTeam = {
    sectionTitle: "Convidar do diretório",
    sectionHint:
        "Busque no diretório da organização e convide uma pessoa por vez para este setor.",
    searchLabel: "Buscar pessoas no diretório",
    searchPlaceholder: "Buscar por nome ou e-mail",
    clearSearch: "Limpar busca",
    listLabel: "Pessoas no diretório",
    count: "{shown} de {total} pessoas",
    loading: "Carregando o diretório",
    emptyTitle: "Nenhuma pessoa para convidar",
    emptyBody:
        "O diretório não tem pessoa ativa para convidar para este setor. A pessoa precisa ter conta na organização.",
    searchEmptyTitle: "Nenhuma pessoa corresponde a esta busca",
    searchEmptyBody: "Tente outro nome ou e-mail.",
    errorTitle: "Não foi possível carregar o diretório",
    errorRetry: "Tentar de novo",
    deniedTitle: "Só um gerente convida pessoas",
    deniedBody:
        "Seu papel nesta organização não pode convidar pessoas para um setor. Peça a um gerente.",
    directoryDeniedTitle: "O diretório negou o acesso",
    directoryDeniedBody:
        "Sua conta não tem permissão para ler o diretório da organização.",
    memberReason: "Já está neste setor",
    invitedReason: "Convite pendente",
    invite: "Convidar para o setor",
    confirmTitle: "Convidar {name} para este setor?",
    confirmBody:
        "A pessoa recebe um convite para este setor. Só um convite é enviado por vez.",
    confirm: "Enviar convite",
    cancel: "Cancelar",
    close: "Fechar",
    successTitle: "Convite enviado",
    successBody: "O convite para {name} está pendente neste setor.",
    inviteErrorTitle: "Não foi possível enviar o convite",
    unexpectedError: "Não foi possível concluir a requisição.",
} as const satisfies Record<string, string>;
