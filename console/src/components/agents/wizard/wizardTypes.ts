import { languageForLocale } from "../../../api/instructions";
import { getLocale } from "../../../i18n";

export type WizardStep = 1 | 2 | 3 | 4;

export type TemplateId = "clinic" | "store" | "services" | "blank";

export type WizardTone = "warm" | "professional" | "direct";

export type WizardDraft = {
    name: string;
    role: string;
    department: string;
    photo: string | null;
    template: TemplateId | null;
    tone: WizardTone | null;
    language: string;
    does: string;
    doesNot: string;
    groups: string[];
    openTest: boolean;
};

export type WizardErrors = {
    name?: string;
    department?: string;
};

export function emptyDraft(): WizardDraft {
    return {
        name: "",
        role: "",
        department: "",
        photo: null,
        template: null,
        tone: null,
        language: languageForLocale(getLocale()),
        does: "",
        doesNot: "",
        groups: [],
        openTest: true,
    };
}

export const ESSENTIAL_TOOLS: readonly string[] = [
    "consultar_base",
    "buscar_produto",
    "enviar_arquivo",
    "transferir",
];

export function initialsOf(name: string): string {
    const first = name.trim().slice(0, 1);
    return first.length === 0 ? "?" : first.toLocaleUpperCase();
}
