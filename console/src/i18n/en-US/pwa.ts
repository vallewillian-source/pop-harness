import { pwa as ptBRPwa } from "../pt-BR/pwa";

export const pwa: Record<keyof typeof ptBRPwa, string> = {
    installPrompt: "Install the app on this device for quick access and alerts.",
    installAction: "Install",
    dismiss: "Dismiss notice",
    channelWhatsapp: "WhatsApp",
    channelInternal: "Internal chat",
    channelSite: "Site chat",
    channelEmail: "Email",
    channelGeneric: "Channel",
    pushTitleMessage: "New message · {department} ({channel})",
    pushBodyMessage: "New message in {department} ({channel}). Tap to open.",
    pushTitleAssigned: "Conversation assigned to you",
    pushBodyAssigned: "A conversation in {department} ({channel}) was forwarded to you.",
};
