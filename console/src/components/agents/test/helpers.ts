import type { TranslationKey } from "../../../i18n/catalog";
import { formatNumber, formatTime } from "../../../i18n/format";
import type { TestMessage, TestSentFile, TestTurn } from "../../../api/testChat";

export type Translate = (key: TranslationKey, params?: Record<string, string | number>) => string;

export function conversationStamp(createdAt: number, locale: string): string {
    const day = new Intl.DateTimeFormat(locale, { day: "2-digit", month: "2-digit" }).format(
        new Date(createdAt),
    );
    return `${day}, ${formatTime(createdAt)}`;
}

export function relativeTime(at: number, now: number, translate: Translate): string {
    const elapsed = Math.max(0, now - at);
    if (elapsed < 60_000) return translate("agentTestTab.relativeNow");
    if (elapsed < 3_600_000) {
        return translate("agentTestTab.relativeMinutes", { count: Math.floor(elapsed / 60_000) });
    }
    if (elapsed < 24 * 3_600_000) {
        return translate("agentTestTab.relativeHours", { count: Math.floor(elapsed / 3_600_000) });
    }
    if (elapsed < 48 * 3_600_000) return translate("agentTestTab.relativeYesterday");
    return translate("agentTestTab.relativeDays", { count: Math.floor(elapsed / 86_400_000) });
}

export function latencyLabel(ms: number, translate: Translate): string {
    return translate("agentTestTab.latency", {
        value: formatNumber(ms / 1000, { minimumFractionDigits: 1, maximumFractionDigits: 1 }),
    });
}

export function readableSize(bytes: number): string {
    if (bytes >= 1024 * 1024) {
        return `${formatNumber(bytes / (1024 * 1024), {
            minimumFractionDigits: 1,
            maximumFractionDigits: 1,
        })} MB`;
    }
    return `${formatNumber(Math.max(1, Math.round(bytes / 1024)))} KB`;
}

export function turnFiles(turn: TestTurn | undefined): TestSentFile[] {
    return turn?.files_out ?? [];
}

export function lastMessageText(messages: TestMessage[]): string | null {
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const text = messages[index]?.text?.trim();
        if (text) return text;
    }
    return null;
}
