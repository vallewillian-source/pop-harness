export const pwa = {
    installPrompt: "Instale o aplicativo no aparelho para acesso rápido e alertas.",
    installAction: "Instalar",
    pushPrompt: "Ative as notificações para avisos de fila e atribuição.",
    pushEnable: "Ativar",
    pushDenied:
        "As notificações estão bloqueadas. Libere-as nas configurações do navegador para receber avisos de fila e atribuição.",
    dismiss: "Dispensar aviso",
    channelWhatsapp: "WhatsApp",
    channelInternal: "Chat interno",
    channelSite: "Chat do site",
    channelEmail: "E-mail",
    channelGeneric: "Canal",
    pushTitleMessage: "Nova mensagem · {department} ({channel})",
    pushBodyMessage: "Nova mensagem no departamento {department} ({channel}). Toque para abrir.",
    pushTitleAssigned: "Conversa atribuída a você",
    pushBodyAssigned: "Atendimento em {department} ({channel}) encaminhado para você.",
} as const satisfies Record<string, string>;
