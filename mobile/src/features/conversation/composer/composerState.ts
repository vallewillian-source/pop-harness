import type { ReplyTarget } from "@console/replies/types";

export const LIMIT_SEND_BYTES = 16 * 1024;
export const COUNTER_FROM = 3500;
export const WHATSAPP_CUT_CHARS = 4000;

export type ComposerFlags = {
    canReply: boolean;
    closed: boolean;
    reopenOnSend: boolean;
    sending: boolean;
};

export type ComposerHintInput = {
    canReply: boolean;
    closed: boolean;
    reopenOnSend: boolean;
    aiActive: boolean;
    actorName: string;
};

export type ComposerHint = {
    key: string;
    params?: Record<string, string>;
};

export function messageByteLength(text: string): number {
    let bytes = 0;
    for (const character of text) {
        const code = character.codePointAt(0) ?? 0;
        if (code <= 0x7f) bytes += 1;
        else if (code <= 0x7ff) bytes += 2;
        else if (code <= 0xffff) bytes += 3;
        else bytes += 4;
    }
    return bytes;
}

export function characterCount(text: string): number {
    return Array.from(text).length;
}

export function composerLocked(flags: ComposerFlags): boolean {
    return !flags.canReply || (flags.closed && !flags.reopenOnSend) || flags.sending;
}

export function composerCanSend(flags: ComposerFlags, draft: string): boolean {
    if (composerLocked(flags)) return false;
    if (draft.trim() === "") return false;
    return messageByteLength(draft) <= LIMIT_SEND_BYTES;
}

export function composerTooLong(draft: string): boolean {
    return messageByteLength(draft) > LIMIT_SEND_BYTES;
}

export function composerShowCounter(draft: string): boolean {
    return characterCount(draft) >= COUNTER_FROM;
}

export function composerWhatsappWarning(channel: string | null, draft: string): boolean {
    return (
        channel === "whatsapp" &&
        characterCount(draft) > WHATSAPP_CUT_CHARS &&
        !composerTooLong(draft)
    );
}

export function composerPlaceholderKey(input: {
    closed: boolean;
    reopenOnSend: boolean;
}): string {
    if (input.closed && input.reopenOnSend) return "conversation.composerReopenPlaceholder";
    if (input.closed) return "conversation.composerClosedPlaceholder";
    return "conversation.composerPlaceholder";
}

export function composerHint(input: ComposerHintInput): ComposerHint {
    if (input.reopenOnSend && input.canReply) {
        return { key: "conversation.composerReopenHint" };
    }
    if (input.closed) {
        return { key: "conversation.closedComposerHint" };
    }
    if (!input.canReply) {
        return { key: "conversation.readOnlyHint" };
    }
    if (input.aiActive) {
        return { key: "conversation.composerAssumeHint" };
    }
    return {
        key: "conversation.composerHumanHint",
        params: { name: input.actorName },
    };
}

export function sendLabelKey(input: { reopenOnSend: boolean; aiActive: boolean }): string {
    if (input.reopenOnSend) return "conversation.sendAndReopen";
    if (input.aiActive) return "conversation.sendAndTakeover";
    return "conversation.send";
}

export function sendButtonVisible(input: { closed: boolean; reopenOnSend: boolean }): boolean {
    return !input.closed || input.reopenOnSend;
}

export type ComposerDraft = {
    text: string;
    reply: ReplyTarget | null;
};

const drafts = new Map<string, ComposerDraft>();

export function composerDraftForKey(key: string): ComposerDraft {
    const stored = drafts.get(key);
    if (stored === undefined) return { text: "", reply: null };
    return { text: stored.text, reply: stored.reply };
}

export function storeComposerDraft(key: string, draft: ComposerDraft): void {
    if (key === "") return;
    if (draft.text === "" && draft.reply === null) {
        drafts.delete(key);
        return;
    }
    drafts.set(key, { text: draft.text, reply: draft.reply });
}

export function clearComposerDraft(key: string): void {
    drafts.delete(key);
}

export function resetComposerDrafts(): void {
    drafts.clear();
}
