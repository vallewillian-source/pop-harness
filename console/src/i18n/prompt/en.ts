import type { PromptText } from "./index";

export const enPromptText: PromptText = {
    templates: {
        clinic: {
            does: "Answers questions about specialties, private prices and insurance plans, and helps book appointments.",
            doesNot:
                "Does not give medical diagnoses, change prescriptions or promise discounts beyond the price list.",
        },
        store: {
            does: "Shows the catalog, answers questions about products, prices and payment methods, and tracks orders.",
            doesNot:
                "Does not invent prices, promise deadlines outside the system or close a sale without confirming the order.",
        },
        services: {
            does: "Explains the services, builds quotes from the price list and tracks delivery deadlines.",
            doesNot:
                "Does not promise discounts beyond the price list, book visits without confirming the address or issue technical reports.",
        },
    },
    principlesHeading: "## Non-negotiable principles",
    fallbackSayDontKnow:
        "If you do not know, say that you do not know and record the question.",
    fallbackTransfer:
        "If you cannot resolve it safely, transfer the conversation to the team with the transfer tool.",
    fallbackEscalate: "Record the need for supervision in an internal comment.",
    scopeHeading: "## Scope",
    scopeDoesLabel: "**What you do:**",
    scopeDoesNotLabel: "**What you do NOT do:**",
    doesHeading: "Does",
    doesNotHeading: "Does not",
};
