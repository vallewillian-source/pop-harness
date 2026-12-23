import type { ConversationAttachment } from "@console/api/conversation";
import { isImageAttachment } from "@console/api/conversationFiles";
import { parseAttachments } from "@console/components/inbox/conversationData";
import {
    canPlayAudio,
    transcriptStateOf,
    transcriptTextOf,
    type TranscriptAttachmentFields,
    type TranscriptState,
} from "@console/media/transcriptState";

export type AttachmentSourceStatus = "idle" | "loading" | "ready" | "error";

export type AttachmentSourceOptions = {
    orgId: string;
    conversationId: string;
    attachmentId: string;
    enabled?: boolean;
};

export type AttachmentSourceState = {
    status: AttachmentSourceStatus;
    url: string | null;
    headers?: Record<string, string>;
    blob: Blob | null;
    targetRef: (node: unknown) => void;
    retry: () => void;
    ensure: () => Promise<Blob>;
};

export type AttachmentDownloadInput = {
    orgId: string;
    conversationId: string;
    attachmentId: string;
    name: string;
    source: Pick<AttachmentSourceState, "status" | "url">;
};

export type AudioEngineStatus =
    | "downloading"
    | "loading"
    | "ready"
    | "playing"
    | "paused"
    | "error"
    | "unsupported";

export type AudioEngineOptions = {
    orgId: string;
    conversationId: string;
    attachmentId: string;
    name: string;
    mime: string | null;
    durationMs?: number | null;
};

export type AudioEngine = {
    status: AudioEngineStatus;
    positionMs: number;
    durationMs: number;
    play: () => void;
    pause: () => void;
    toggle: () => void;
    retry: () => void;
    seek: (positionMs: number) => void;
};

function rawEntries(value: unknown): unknown[] {
    if (Array.isArray(value)) return value;
    if (value !== null && typeof value === "object") {
        const record = value as Record<string, unknown>;
        if (Array.isArray(record.items)) return record.items;
        if (Array.isArray(record.attachments)) return record.attachments;
    }
    return [];
}

function optionalString(
    record: Record<string, unknown>,
    key: string,
): string | null | undefined {
    const value = record[key];
    if (value === undefined) return undefined;
    if (value === null) return null;
    if (typeof value === "string") return value;
    if (typeof value === "number") return String(value);
    return undefined;
}

function optionalNumber(
    record: Record<string, unknown>,
    key: string,
): number | null | undefined {
    const value = record[key];
    if (value === undefined) return undefined;
    if (value === null) return null;
    return typeof value === "number" && Number.isFinite(value) ? value : undefined;
}

function optionalBoolean(
    record: Record<string, unknown>,
    key: string,
): boolean | undefined {
    const value = record[key];
    return typeof value === "boolean" ? value : undefined;
}

function withMediaFields(
    base: ConversationAttachment,
    raw: Record<string, unknown>,
): ConversationAttachment {
    const next: ConversationAttachment = { ...base };
    const kind = optionalString(raw, "kind");
    if (kind !== undefined) next.kind = kind;
    const mediaState = optionalString(raw, "media_state");
    if (mediaState !== undefined) next.mediaState = mediaState;
    const mediaReason = optionalString(raw, "media_reason");
    if (mediaReason !== undefined) next.mediaReason = mediaReason;
    const voice = optionalBoolean(raw, "voice");
    if (voice !== undefined) next.voice = voice;
    const forwarded = optionalBoolean(raw, "forwarded");
    if (forwarded !== undefined) next.forwarded = forwarded;
    const dangerous = optionalBoolean(raw, "dangerous");
    if (dangerous !== undefined) next.dangerous = dangerous;
    const durationMs = optionalNumber(raw, "duration_ms");
    if (durationMs !== undefined) next.durationMs = durationMs;
    const extractionStatus = optionalString(raw, "extraction_status");
    if (extractionStatus !== undefined) next.extractionStatus = extractionStatus;
    const extractionReason = optionalString(raw, "extraction_reason");
    if (extractionReason !== undefined) next.extractionReason = extractionReason;
    const extractionTruncated = optionalBoolean(raw, "extraction_truncated");
    if (extractionTruncated !== undefined) next.extractionTruncated = extractionTruncated;
    const transcriptionStatus = optionalString(raw, "transcription_status");
    if (transcriptionStatus !== undefined) next.transcriptionStatus = transcriptionStatus;
    const transcriptionText = optionalString(raw, "transcription_text");
    if (transcriptionText !== undefined) next.transcriptionText = transcriptionText;
    const transcriptionLanguage = optionalString(raw, "transcription_language");
    if (transcriptionLanguage !== undefined) next.transcriptionLanguage = transcriptionLanguage;
    const transcriptionModel = optionalString(raw, "transcription_model");
    if (transcriptionModel !== undefined) next.transcriptionModel = transcriptionModel;
    const transcriptionCostMicros = optionalNumber(raw, "transcription_cost_micros");
    if (transcriptionCostMicros !== undefined) {
        next.transcriptionCostMicros = transcriptionCostMicros;
    }
    return next;
}

export function parseMessageAttachments(value: unknown): ConversationAttachment[] {
    const parsed = parseAttachments(value);
    const entries = rawEntries(value);
    if (entries.length === 0) return parsed;
    const overlays = new Map<string, Record<string, unknown>>();
    entries.forEach((entry, index) => {
        if (entry === null || typeof entry !== "object") return;
        const raw = entry as Record<string, unknown>;
        const id =
            optionalString(raw, "id") ??
            optionalString(raw, "attachment_id") ??
            optionalString(raw, "attachmentId") ??
            `attachment-${index}`;
        if (id !== null && !overlays.has(id)) overlays.set(id, raw);
    });
    return parsed.map((attachment) => {
        const raw = overlays.get(attachment.id);
        return raw === undefined ? attachment : withMediaFields(attachment, raw);
    });
}

function transcriptFieldsOf(
    attachment: ConversationAttachment,
): TranscriptAttachmentFields {
    return {
        kind: attachment.kind ?? null,
        mime: attachment.mime,
        media_state: attachment.mediaState ?? null,
        dangerous: attachment.dangerous ?? null,
        transcription_status: attachment.transcriptionStatus ?? null,
        transcription_text: attachment.transcriptionText ?? null,
    };
}

export function attachmentTranscriptState(
    attachment: ConversationAttachment,
): TranscriptState {
    return transcriptStateOf(transcriptFieldsOf(attachment));
}

export function attachmentTranscriptText(
    attachment: ConversationAttachment,
): string | null {
    return transcriptTextOf(transcriptFieldsOf(attachment));
}

export function isDangerousAttachment(attachment: ConversationAttachment): boolean {
    return attachment.dangerous === true;
}

export function isPendingAttachment(attachment: ConversationAttachment): boolean {
    return attachment.mediaState === "pending";
}

export function isFailedAttachment(attachment: ConversationAttachment): boolean {
    return attachment.mediaState === "failed";
}

export function isStickerAttachment(attachment: ConversationAttachment): boolean {
    return attachment.kind === "sticker";
}

export function isPlayableAudioAttachment(attachment: ConversationAttachment): boolean {
    return attachment.kind === "audio" && canPlayAudio(transcriptFieldsOf(attachment));
}

export function isDisplayableImageAttachment(
    attachment: ConversationAttachment,
): boolean {
    if (
        isDangerousAttachment(attachment) ||
        isPendingAttachment(attachment) ||
        isFailedAttachment(attachment)
    ) {
        return false;
    }
    if (attachment.kind === "image" || attachment.kind === "sticker") return true;
    if (attachment.kind !== null && attachment.kind !== undefined) return false;
    return isImageAttachment(attachment);
}
