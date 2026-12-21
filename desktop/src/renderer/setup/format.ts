import type { Locale, LocalServerState, LocalSettingsSnapshot } from "../../shared/bridge";
import { resolveLocale, type Translator } from "../i18n";

export type WizardStepId = "check" | "org" | "ai" | "knowledge" | "installing" | "done";

export type SetupDraft = {
    organizationName: string;
    defaultLocale: Locale;
    llmUrlBase: string;
    llmModel: string;
    llmApiKey: string;
    installModel: boolean;
};

export function detectPlatformLabel(userAgent: string): string {
    if (/Windows/i.test(userAgent)) {
        return "Windows x64";
    }
    if (/Mac OS X|Macintosh/i.test(userAgent)) {
        return "macOS";
    }
    if (/Linux/i.test(userAgent)) {
        return /aarch64|arm64/i.test(userAgent) ? "Linux arm64" : "Linux x64";
    }
    return "Linux x64";
}

export function detectMemoryGb(): number | null {
    if (typeof navigator === "undefined") {
        return null;
    }
    const value = (navigator as Navigator & { deviceMemory?: unknown }).deviceMemory;
    return typeof value === "number" && Number.isFinite(value) && value > 0 ? value : null;
}

export function requiredGigabytesFromMessage(message: string): string | null {
    const match = /at least\s+(\d+)\s+bytes/.exec(message);
    if (match === null || match[1] === undefined) {
        return null;
    }
    const bytes = Number.parseInt(match[1], 10);
    if (!Number.isFinite(bytes) || bytes <= 0) {
        return null;
    }
    const gigabytes = bytes / 1024 ** 3;
    const rounded = Math.round(gigabytes * 10) / 10;
    return Number.isInteger(rounded) ? String(rounded) : rounded.toFixed(1);
}

export function parsePortFromOutput(output: string): number | null {
    const match = /^port\s*=\s*(\d+)\s*$/m.exec(output);
    if (match === null || match[1] === undefined) {
        return null;
    }
    const port = Number.parseInt(match[1], 10);
    return Number.isInteger(port) && port > 0 ? port : null;
}

export function isValidProviderUrl(value: string): boolean {
    if (value === "" || value !== value.trim()) {
        return false;
    }
    let parsed: URL;
    try {
        parsed = new URL(value);
    } catch {
        return false;
    }
    if (parsed.protocol !== "http:" && parsed.protocol !== "https:") {
        return false;
    }
    if (parsed.username !== "" || parsed.password !== "") {
        return false;
    }
    if (parsed.hostname === "") {
        return false;
    }
    return parsed.search === "" && parsed.hash === "";
}

export function initialDraft(settings: LocalSettingsSnapshot, locale: Locale, t: Translator): SetupDraft {
    const saved = settings.setup;
    const defaultLocale = saved.defaultLocale === null ? locale : resolveLocale(saved.defaultLocale);
    return {
        organizationName: saved.organizationName ?? t("org.nameDefault"),
        defaultLocale,
        llmUrlBase: saved.llmUrlBase ?? "",
        llmModel: saved.llmModel ?? "",
        llmApiKey: "",
        installModel: saved.installModel,
    };
}

export function initialWizardStep(localState: LocalServerState, settings: LocalSettingsSnapshot): WizardStepId {
    const completed = new Set(localState.completedSteps);
    if (
        completed.has("config") ||
        completed.has("migrate") ||
        completed.has("model") ||
        completed.has("token") ||
        completed.has("organization")
    ) {
        return "installing";
    }
    if (!completed.has("check")) {
        return "check";
    }
    const organizationName = settings.setup.organizationName;
    if (organizationName === null || organizationName.trim() === "") {
        return "org";
    }
    if (settings.setup.llmUrlBase === null || settings.setup.llmModel === null) {
        return "ai";
    }
    return "knowledge";
}

export function serverAddress(port: number | null, fallbackOrigin: string | null): string | null {
    if (port !== null && port > 0) {
        return `http://127.0.0.1:${port}`;
    }
    return fallbackOrigin;
}
