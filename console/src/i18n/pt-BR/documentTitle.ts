export const documentTitle = {
    withPage: "{page} · {product}",
    withSection: "{page} · {section} · {product}",
    fallback: "Console · {product}",
    login: "Entrar",
    signup: "Criar conta",
    passwordForgot: "Recuperar senha",
    passwordReset: "Nova senha",
    conversation: "Conversa",
    internalChat: "Conversa interna",
    connectWhatsapp: "Conectar WhatsApp",
    newAssistant: "Novo assistente",
    assistant: "Assistente",
} as const satisfies Record<string, string>;
