export const directoryTeam = {
    sectionTitle: "Convidar do diretório",
    sectionHint:
        "Busque no diretório da equipe e convide uma pessoa por vez para este departamento.",
    searchLabel: "Buscar pessoas no diretório",
    searchPlaceholder: "Buscar por nome",
    clearSearch: "Limpar busca",
    listLabel: "Pessoas no diretório",
    count: "{shown} de {total} pessoas",
    loading: "Carregando o diretório",
    emptyTitle: "Nenhuma pessoa para convidar",
    emptyBody:
        "O diretório da equipe não tem pessoa ativa para convidar para este departamento. A pessoa precisa ter conta ativa na organização.",
    searchEmptyTitle: "Nenhuma pessoa corresponde a esta busca",
    searchEmptyBody: "Tente outro nome.",
    errorTitle: "Não foi possível carregar o diretório",
    errorRetry: "Tentar de novo",
    deniedTitle: "Só um gerente convida pessoas",
    deniedBody:
        "Seu papel nesta organização não pode convidar pessoas para um departamento. Peça a um gerente.",
    directoryDeniedTitle: "O diretório negou o acesso",
    directoryDeniedBody:
        "Sua conta não tem permissão para ler o diretório da equipe.",
    memberReason: "Já está neste departamento",
    invitedReason: "Convite pendente",
    invite: "Convidar para o departamento",
    confirmTitle: "Convidar {name} para este departamento?",
    confirmBody:
        "A pessoa recebe um convite para este departamento. Só um convite é enviado por vez.",
    confirm: "Enviar convite",
    cancel: "Cancelar",
    close: "Fechar",
    successTitle: "Convite enviado",
    successBody: "O convite para {name} está pendente neste departamento.",
    inviteErrorTitle: "Não foi possível enviar o convite",
    unexpectedError: "Não foi possível concluir a requisição.",
} as const satisfies Record<string, string>;
