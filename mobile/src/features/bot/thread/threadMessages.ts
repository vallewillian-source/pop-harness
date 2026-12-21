import { useSyncExternalStore } from "react";
import type { AssistantResource } from "@console/api/assistant";

export type BotChatMessage = {
    id: string;
    role: "user" | "assistant" | "system";
    text: string;
    createdAt: number;
    pending?: boolean;
    resources?: AssistantResource[];
};

const EMPTY: BotChatMessage[] = [];
const messages = new Map<string, BotChatMessage[]>();
const listeners = new Set<() => void>();

function emit(): void {
    for (const listener of listeners) listener();
}

function subscribe(listener: () => void): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

export function botThreadMessages(threadId: string): BotChatMessage[] {
    return messages.get(threadId) ?? EMPTY;
}

export function useBotThreadMessages(threadId: string): BotChatMessage[] {
    return useSyncExternalStore(
        subscribe,
        () => botThreadMessages(threadId),
        () => EMPTY,
    );
}

export function appendBotMessages(threadId: string, additions: BotChatMessage[]): void {
    const current = botThreadMessages(threadId);
    messages.set(threadId, [...current, ...additions]);
    emit();
}

export function patchBotMessage(
    threadId: string,
    messageId: string,
    patch: Partial<BotChatMessage> | ((message: BotChatMessage) => BotChatMessage),
): void {
    const current = botThreadMessages(threadId);
    if (!current.some((message) => message.id === messageId)) return;
    messages.set(
        threadId,
        current.map((message) => {
            if (message.id !== messageId) return message;
            return typeof patch === "function" ? patch(message) : { ...message, ...patch };
        }),
    );
    emit();
}

export function resetBotThreadMessages(): void {
    messages.clear();
    emit();
}
