import { useSyncExternalStore } from "react";
import type { AssistantTrayItem } from "@console/api/assistant";

const updates = new Map<string, AssistantTrayItem[]>();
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

export function botTrayUpdate(threadId: string): AssistantTrayItem[] | null {
    return updates.get(threadId) ?? null;
}

export function useBotTrayUpdate(threadId: string): AssistantTrayItem[] | null {
    return useSyncExternalStore(
        subscribe,
        () => botTrayUpdate(threadId),
        () => null,
    );
}

export function publishBotTrayUpdate(threadId: string, items: AssistantTrayItem[]): void {
    updates.set(threadId, items);
    emit();
}

export function resetBotTrayUpdates(): void {
    updates.clear();
    emit();
}
