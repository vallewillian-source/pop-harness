export const documentTitle = {
    withPage: "{page} · {product}",
    withSection: "{page} · {section} · {product}",
    fallback: "Console · {product}",
    login: "Sign in",
    signup: "Create account",
    passwordForgot: "Recover password",
    passwordReset: "New password",
    conversation: "Conversation",
    internalChat: "Internal chat",
    connectWhatsapp: "Connect WhatsApp",
    newAssistant: "New assistant",
    assistant: "Assistant",
} as const satisfies Record<string, string>;
