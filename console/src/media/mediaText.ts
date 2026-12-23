import type {
    ExtractionReason,
    MediaKind,
    MediaReason,
} from "../api/conversation";
import type { InboxLastMessageMedia } from "../api/inbox";
import { flatCatalogs, type TranslationKey } from "../i18n/catalog";
import type { Locale } from "../i18n/types";
import type { TranscriptState } from "./transcriptState";

export type UnsupportedContentKey =
    | "audio"
    | "video"
    | "sticker"
    | "contact"
    | "location"
    | "poll"
    | "file"
    | "file_too_large"
    | "file_unavailable";

export const UNSUPPORTED_HISTORY_TEXTS: Record<UnsupportedContentKey, string> = {
    audio: "[The customer sent an audio message, which the system cannot open]",
    video: "[The customer sent a video message, which the system cannot open]",
    sticker: "[The customer sent a sticker, which the system cannot open]",
    contact: "[The customer sent a contact, which the system cannot open]",
    location: "[The customer sent a location, which the system cannot open]",
    poll: "[The customer sent a poll, which the system cannot open]",
    file: "[The customer sent a file, which the system cannot open]",
    file_too_large:
        "[The customer sent a file that is above the size limit, which the system cannot open]",
    file_unavailable:
        "[The customer sent a file that could not be downloaded, which the system cannot open]",
};

const UNSUPPORTED_KEYS_BY_TEXT = new Map<string, UnsupportedContentKey>(
    Object.entries(UNSUPPORTED_HISTORY_TEXTS).map(([key, sentence]) => [
        sentence,
        key as UnsupportedContentKey,
    ]),
);

const UNSUPPORTED_TRANSLATION_KEYS: Record<UnsupportedContentKey, TranslationKey> = {
    audio: "conversation.media.unsupported.audio",
    video: "conversation.media.unsupported.video",
    sticker: "conversation.media.unsupported.sticker",
    contact: "conversation.media.unsupported.contact",
    location: "conversation.media.unsupported.location",
    poll: "conversation.media.unsupported.poll",
    file: "conversation.media.unsupported.file",
    file_too_large: "conversation.media.unsupported.fileTooLarge",
    file_unavailable: "conversation.media.unsupported.fileUnavailable",
};

export function catalogText(
    locale: Locale,
    key: TranslationKey,
    params?: Record<string, string | number>,
): string {
    const catalog = flatCatalogs[locale] ?? flatCatalogs["en-US"];
    const template = catalog[key] ?? flatCatalogs["en-US"][key] ?? key;
    if (!params) return template;
    return template.replace(/\{(\w+)\}/g, (match, name: string) => {
        const value = params[name];
        return value === undefined ? match : String(value);
    });
}

export function unsupportedContentKeyForText(
    text: string | null | undefined,
): UnsupportedContentKey | null {
    if (text === null || text === undefined) return null;
    return UNSUPPORTED_KEYS_BY_TEXT.get(text) ?? null;
}

export function isUnsupportedHistoryText(text: string | null | undefined): boolean {
    return unsupportedContentKeyForText(text) !== null;
}

export function translateUnsupportedText(
    text: string | null | undefined,
    locale: Locale,
): string | null {
    const key = unsupportedContentKeyForText(text);
    if (key === null) return null;
    return catalogText(locale, UNSUPPORTED_TRANSLATION_KEYS[key]);
}

export function formatDurationMs(durationMs: number | null | undefined): string {
    if (durationMs === null || durationMs === undefined) return "";
    if (!Number.isFinite(durationMs) || durationMs < 0) return "";
    const totalSeconds = Math.round(durationMs / 1000);
    const seconds = totalSeconds % 60;
    const totalMinutes = Math.floor(totalSeconds / 60);
    if (totalMinutes < 60) {
        return `${totalMinutes}:${String(seconds).padStart(2, "0")}`;
    }
    const hours = Math.floor(totalMinutes / 60);
    const minutes = totalMinutes % 60;
    return `${hours}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
}

const KIND_KEYS: Record<string, TranslationKey> = {
    image: "conversation.media.kind.image",
    audio: "conversation.media.kind.audio",
    video: "conversation.media.kind.video",
    sticker: "conversation.media.kind.sticker",
    document: "conversation.media.kind.document",
};

export function mediaKindLabel(kind: MediaKind | string | null | undefined, locale: Locale): string {
    if (typeof kind === "string" && kind !== "") {
        const key = KIND_KEYS[kind];
        if (key !== undefined) return catalogText(locale, key);
    }
    return catalogText(locale, "conversation.media.kind.file");
}

export type MessagePreviewInput = {
    text?: string | null;
    media?: InboxLastMessageMedia | null;
};

export function messagePreviewText(message: MessagePreviewInput, locale: Locale): string {
    const rawText = message.text ?? "";
    const unsupportedKey = unsupportedContentKeyForText(rawText);
    const caption = unsupportedKey === null ? rawText.trim() : "";
    if (caption !== "") return caption;

    const media = message.media ?? null;
    const transcription = (media?.transcription ?? "").trim();
    if (transcription !== "") return transcription;

    if (unsupportedKey !== null) {
        switch (unsupportedKey) {
            case "contact":
            case "location":
            case "poll":
                return catalogText(locale, UNSUPPORTED_TRANSLATION_KEYS[unsupportedKey]);
            case "audio":
                return previewForKind("audio", media, locale);
            case "video":
                return previewForKind("video", media, locale);
            case "sticker":
                return catalogText(locale, "inbox.previewSticker");
            default:
                return catalogText(locale, "inbox.previewFile");
        }
    }

    if (media === null) return "";
    return previewForKind(media.kind, media, locale);
}

function previewForKind(
    kind: MediaKind | string | null | undefined,
    media: InboxLastMessageMedia | null,
    locale: Locale,
): string {
    switch (kind) {
        case "image":
            return catalogText(locale, "inbox.previewImage");
        case "audio": {
            const duration = formatDurationMs(media?.duration_ms);
            return duration === ""
                ? catalogText(locale, "inbox.previewAudio")
                : catalogText(locale, "inbox.previewAudioDuration", { duration });
        }
        case "video": {
            const duration = formatDurationMs(media?.duration_ms);
            return duration === ""
                ? catalogText(locale, "inbox.previewVideo")
                : catalogText(locale, "inbox.previewVideoDuration", { duration });
        }
        case "sticker":
            return catalogText(locale, "inbox.previewSticker");
        case "document": {
            const name = (media?.name ?? "").trim();
            return name === ""
                ? catalogText(locale, "inbox.previewDocumentGeneric")
                : catalogText(locale, "inbox.previewDocument", { name });
        }
        default:
            return catalogText(locale, "inbox.previewFile");
    }
}

export type AudioPlayerState =
    | "downloading"
    | "ready"
    | "loading"
    | "playing"
    | "paused"
    | "error"
    | "unsupported"
    | "transcribing";

export type AudioPlayerAction = "play" | "pause" | "retry" | "download";

const PLAYER_STATE_KEYS: Record<AudioPlayerState, TranslationKey> = {
    downloading: "conversation.media.player.stateDownloading",
    ready: "conversation.media.player.stateReady",
    loading: "conversation.media.player.stateLoading",
    playing: "conversation.media.player.statePlaying",
    paused: "conversation.media.player.statePaused",
    error: "conversation.media.player.stateError",
    unsupported: "conversation.media.player.unsupportedFormat",
    transcribing: "conversation.media.transcription.pending",
};

export function audioPlayerStateLabel(state: AudioPlayerState, locale: Locale): string {
    return catalogText(locale, PLAYER_STATE_KEYS[state]);
}

const PLAYER_ACTION_KEYS: Record<AudioPlayerAction, TranslationKey> = {
    play: "conversation.media.player.play",
    pause: "conversation.media.player.pause",
    retry: "conversation.media.player.retry",
    download: "conversation.media.player.download",
};

export function audioPlayerActionLabel(action: AudioPlayerAction, locale: Locale): string {
    return catalogText(locale, PLAYER_ACTION_KEYS[action]);
}

export function audioPlayerPositionLabel(
    currentMs: number | null | undefined,
    totalMs: number | null | undefined,
    locale: Locale,
): string {
    return catalogText(locale, "conversation.media.player.position", {
        current: formatDurationMs(currentMs),
        total: formatDurationMs(totalMs),
    });
}

const TRANSCRIPT_STATE_KEYS: Record<TranscriptState, TranslationKey> = {
    pending: "conversation.media.transcription.pending",
    ok: "conversation.media.transcription.label",
    failed: "conversation.media.transcription.unavailable",
    too_long: "conversation.media.transcription.tooLong",
    unsupported: "conversation.media.transcription.unsupported",
    disabled: "conversation.media.transcription.disabled",
    empty: "conversation.media.transcription.empty",
    none: "conversation.media.transcription.none",
};

export function transcriptStateLabel(state: TranscriptState, locale: Locale): string {
    return catalogText(locale, TRANSCRIPT_STATE_KEYS[state]);
}

export function mediaStateLabel(state: "pending" | "failed", locale: Locale): string {
    return catalogText(
        locale,
        state === "pending"
            ? "conversation.media.state.pending"
            : "conversation.media.state.failed",
    );
}

const MEDIA_REASON_KEYS: Record<string, TranslationKey> = {
    expired: "conversation.media.reason.expired",
    too_large: "conversation.media.reason.too_large",
    download_failed: "conversation.media.reason.download_failed",
    storage_low: "conversation.media.reason.storage_low",
};

export function mediaReasonLabel(
    reason: MediaReason | string | null | undefined,
    locale: Locale,
): string {
    const key = typeof reason === "string" ? MEDIA_REASON_KEYS[reason] : undefined;
    return catalogText(locale, key ?? "conversation.media.state.failed");
}

const EXTRACTION_REASON_KEYS: Record<string, TranslationKey> = {
    password: "conversation.media.extraction.password",
    damaged: "conversation.media.extraction.damaged",
    timeout: "conversation.media.extraction.timeout",
    too_large: "conversation.media.extraction.too_large",
    no_text: "conversation.media.extraction.no_text",
    unsupported: "conversation.media.extraction.unsupported",
    dangerous: "conversation.media.extraction.dangerous",
};

export function extractionReasonLabel(
    reason: ExtractionReason | string | null | undefined,
    locale: Locale,
): string {
    const key = typeof reason === "string" ? EXTRACTION_REASON_KEYS[reason] : undefined;
    return catalogText(locale, key ?? "conversation.media.extraction.failed");
}

export function extractionTruncatedLabel(locale: Locale): string {
    return catalogText(locale, "conversation.media.extraction.truncated");
}

export function dangerousFileWarning(locale: Locale): string {
    return catalogText(locale, "conversation.media.dangerous.warning");
}

export function sendUnconfirmedLabel(locale: Locale): string {
    return catalogText(locale, "conversation.media.send.unconfirmed");
}

export function mediaBadgeLabel(badge: "voice" | "forwarded", locale: Locale): string {
    return catalogText(
        locale,
        badge === "voice" ? "conversation.media.badge.voice" : "conversation.media.badge.forwarded",
    );
}
