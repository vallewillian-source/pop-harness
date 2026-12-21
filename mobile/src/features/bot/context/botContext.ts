import { snapshotFor, type AssistantLevel } from "@console/assistant/snapshot";
import type { AffordanceRegistry } from "@console/assistant/registry";
import type { AccessLevel } from "@console/session/access";

const EMPTY_REGISTRY = { all: () => [] } as unknown as AffordanceRegistry;

const pending = new Map<string, string>();

export function assistantLevelFor(level: AccessLevel): AssistantLevel {
    if (level === "write" || level === "admin") return level;
    if (level === "platform") return "admin";
    return "read";
}

export function conversationBotContext(conversationId: string, level: AccessLevel): string {
    return snapshotFor(
        {
            route: "inbox.conversation",
            level: assistantLevelFor(level),
            scope: `conversation:${conversationId}`,
        },
        EMPTY_REGISTRY,
    );
}

export function setPendingBotContext(threadId: string, context: string): void {
    pending.set(threadId, context);
}

export function peekPendingBotContext(threadId: string): string | null {
    return pending.get(threadId) ?? null;
}

export function takePendingBotContext(threadId: string): string | null {
    const context = pending.get(threadId) ?? null;
    pending.delete(threadId);
    return context;
}

export function resetPendingBotContexts(): void {
    pending.clear();
}
