import type { TranslationKey } from "../../../i18n/catalog";
import { promptTextOf } from "../../../i18n/prompt";
import type { TemplateId, WizardTone } from "./wizardTypes";

export type TemplateSpec = {
    id: TemplateId;
    nameKey: TranslationKey;
    hintKey: TranslationKey;
    tone: WizardTone | null;
};

export const TEMPLATES: readonly TemplateSpec[] = [
    {
        id: "clinic",
        nameKey: "agentWizard.tplClinic",
        hintKey: "agentWizard.tplClinicHint",
        tone: "warm",
    },
    {
        id: "store",
        nameKey: "agentWizard.tplStore",
        hintKey: "agentWizard.tplStoreHint",
        tone: "professional",
    },
    {
        id: "services",
        nameKey: "agentWizard.tplServices",
        hintKey: "agentWizard.tplServicesHint",
        tone: "direct",
    },
    {
        id: "blank",
        nameKey: "agentWizard.tplBlank",
        hintKey: "agentWizard.tplBlankHint",
        tone: null,
    },
];

export function templateAuthoredText(
    id: TemplateId,
    language: string,
): { does: string; doesNot: string } {
    if (id === "blank") return { does: "", doesNot: "" };
    const text = promptTextOf(language).templates[id];
    return { does: text.does, doesNot: text.doesNot };
}

export const TONES: readonly { id: WizardTone; labelKey: TranslationKey }[] = [
    { id: "warm", labelKey: "agentWizard.toneWarm" },
    { id: "professional", labelKey: "agentWizard.toneProfessional" },
    { id: "direct", labelKey: "agentWizard.toneDirect" },
];

export const TONE_REVIEW_KEYS: Record<WizardTone, TranslationKey> = {
    warm: "agentWizard.reviewToneWarm",
    professional: "agentWizard.reviewToneProfessional",
    direct: "agentWizard.reviewToneDirect",
};

export const TEMPLATE_REVIEW_KEYS: Record<
    Exclude<TemplateId, "blank">,
    TranslationKey
> = {
    clinic: "agentWizard.reviewTplClinic",
    store: "agentWizard.reviewTplStore",
    services: "agentWizard.reviewTplServices",
};

const QUERY_ALIASES = new Map<string, TemplateId>([
    ["clinica", "clinic"],
    ["clinic", "clinic"],
    ["loja", "store"],
    ["store", "store"],
    ["servicos", "services"],
    ["services", "services"],
    ["zero", "blank"],
    ["blank", "blank"],
]);

export function templateById(id: TemplateId | null): TemplateSpec | null {
    if (id === null) return null;
    return TEMPLATES.find((item) => item.id === id) ?? null;
}

export function templateFromQuery(value: string | null): TemplateId | null {
    if (value === null) return null;
    return QUERY_ALIASES.get(value.trim().toLowerCase()) ?? null;
}
