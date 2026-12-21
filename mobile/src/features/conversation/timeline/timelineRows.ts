import type { ConversationMessage } from "@console/api/conversation";
import {
    messageSide,
    unreadDividerIndex,
    type MessageSide,
} from "@console/components/inbox/conversationData";

export type TimelineRow =
    | { kind: "day"; key: string; label: string }
    | { kind: "unread"; key: string; count: number }
    | { kind: "message"; key: string; message: ConversationMessage; side: MessageSide }
    | { kind: "system"; key: string; message: ConversationMessage };

export function localDayKey(timestamp: number): string {
    const date = new Date(timestamp);
    const month = String(date.getMonth() + 1).padStart(2, "0");
    const day = String(date.getDate()).padStart(2, "0");
    return `${date.getFullYear()}-${month}-${day}`;
}

function previousDayKey(now: number): string {
    const date = new Date(now);
    date.setDate(date.getDate() - 1);
    return localDayKey(date.getTime());
}

export function formatTimelineTime(locale: string, timestamp: number): string {
    try {
        return new Intl.DateTimeFormat(locale, {
            hour: "2-digit",
            minute: "2-digit",
        }).format(new Date(timestamp));
    } catch {
        const date = new Date(timestamp);
        return `${String(date.getHours()).padStart(2, "0")}:${String(date.getMinutes()).padStart(2, "0")}`;
    }
}

export function formatDayDate(locale: string, timestamp: number): string {
    try {
        return new Intl.DateTimeFormat(locale, {
            year: "numeric",
            month: "2-digit",
            day: "2-digit",
        }).format(new Date(timestamp));
    } catch {
        return new Date(timestamp).toDateString();
    }
}

export function dayLabelFor(
    timestamp: number,
    locale: string,
    translate: (key: string) => string,
    now: number = Date.now(),
): string {
    const key = localDayKey(timestamp);
    if (key === localDayKey(now)) return translate("conversation.dayToday");
    if (key === previousDayKey(now)) return translate("conversation.dayYesterday");
    return formatDayDate(locale, timestamp);
}

export type BuildTimelineRowsInput = {
    messages: ConversationMessage[];
    unreadMarker: string | null;
    unread: number;
    viewerId: string | null;
    locale: string;
    translate: (key: string) => string;
    now?: number;
};

export function buildTimelineRows(input: BuildTimelineRowsInput): TimelineRow[] {
    const rows: TimelineRow[] = [];
    const dividerIndex = unreadDividerIndex(
        input.messages,
        input.unreadMarker,
        input.unread,
        input.viewerId,
    );
    const now = input.now ?? Date.now();
    let currentDay: string | null = null;
    input.messages.forEach((message, index) => {
        const dayKey = localDayKey(message.created_at);
        if (dayKey !== currentDay) {
            currentDay = dayKey;
            rows.push({
                kind: "day",
                key: `day-${dayKey}`,
                label: dayLabelFor(message.created_at, input.locale, input.translate, now),
            });
        }
        if (index === dividerIndex) {
            rows.push({ kind: "unread", key: "unread", count: input.unread });
        }
        const side = messageSide(message);
        if (side === "system") {
            rows.push({ kind: "system", key: `system-${message.id}`, message });
        } else {
            rows.push({
                kind: "message",
                key: `message-${message.id}`,
                message,
                side,
            });
        }
    });
    return rows;
}
