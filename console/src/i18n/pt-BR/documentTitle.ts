export const documentTitle = {
    withPage: "{page} · {product}",
    withSection: "{page} · {section} · {product}",
    fallback: "Console · {product}",
    login: "Entrar",
    conversation: "Conversa",
    internalChat: "Conversa interna",
    connectWhatsapp: "Conectar WhatsApp",
    newAssistant: "Novo assistente",
    assistant: "Assistente",
} as const satisfies Record<string, string>;
