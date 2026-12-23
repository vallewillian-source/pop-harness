import type { MediaKind, MediaState, TranscriptionStatus } from "../api/conversation";

export type TranscriptState =
    | "pending"
    | "ok"
    | "failed"
    | "too_long"
    | "unsupported"
    | "disabled"
    | "empty"
    | "none";

export const TRANSCRIPT_STATES: readonly TranscriptState[] = [
    "pending",
    "ok",
    "failed",
    "too_long",
    "unsupported",
    "disabled",
    "empty",
    "none",
];

const KNOWN_TRANSCRIPT_STATES = new Set<string>(TRANSCRIPT_STATES);

export type TranscriptAttachmentFields = {
    kind?: MediaKind | null;
    mime?: string | null;
    media_state?: MediaState | null;
    dangerous?: boolean | null;
    transcription_status?: TranscriptionStatus | null;
    transcription_text?: string | null;
};

export function isAudioAttachment(attachment: {
    kind?: MediaKind | null;
    mime?: string | null;
}): boolean {
    if (attachment.kind === "audio") return true;
    if (attachment.kind !== null && attachment.kind !== undefined) return false;
    const mime = (attachment.mime ?? "").split(";")[0]?.trim().toLowerCase() ?? "";
    return mime.startsWith("audio/");
}

export function transcriptStateOf(attachment: TranscriptAttachmentFields): TranscriptState {
    const raw = attachment.transcription_status;
    const text = attachment.transcription_text ?? "";
    if (typeof raw === "string" && KNOWN_TRANSCRIPT_STATES.has(raw)) {
        if (raw === "ok") return text.trim() === "" ? "empty" : "ok";
        return raw as TranscriptState;
    }
    return text.trim() === "" ? "none" : "ok";
}

export function transcriptTextOf(attachment: TranscriptAttachmentFields): string | null {
    if (transcriptStateOf(attachment) !== "ok") return null;
    const text = (attachment.transcription_text ?? "").trim();
    return text === "" ? null : text;
}

export function canPlayAudio(attachment: TranscriptAttachmentFields): boolean {
    if (!isAudioAttachment(attachment)) return false;
    if (attachment.dangerous === true) return false;
    const state = attachment.media_state;
    if (state === null || state === undefined) return true;
    return state === "ready";
}
