import { common as ptBRCommon } from "../pt-BR/common";

export const common: Record<keyof typeof ptBRCommon, string> = {
    appName: "POP Harness",
    languageSwitcherLabel: "Language",
    languagePortuguese: "Portuguese (Brazil)",
    languageEnglish: "English (United States)",
    moreInfo: "More information",
    loading: "Loading…",
    save: "Save",
    cancel: "Cancel",
    closeNavigation: "Close navigation",
    searchNotReadyTitle: "Search is not set up on this server",
    searchNotReadyBody:
        "Saved items will not be found until an administrator installs the search model.",
};
