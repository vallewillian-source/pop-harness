import {
    useCallback,
    useEffect,
    useId,
    useMemo,
    useRef,
    useState,
    type CSSProperties,
} from "react";
import { SofaButton, SofaIcon } from "@sofacoding/sofa-ui";
import type { ConversationAttachment } from "../../api/conversation";
import { downloadAttachment, fileExtension } from "../../api/conversationFiles";
import { useAttachmentSource } from "../../hooks/useAttachmentSource";
import { useI18n } from "../../i18n";
import { audioSession } from "../../media/audioSession";
import {
    audioPlayerActionLabel,
    audioPlayerPositionLabel,
    audioPlayerStateLabel,
    mediaBadgeLabel,
    mediaKindLabel,
    transcriptStateLabel,
} from "../../media/mediaText";
import {
    isAudioAttachment,
    transcriptStateOf,
    transcriptTextOf,
} from "../../media/transcriptState";

export const AUDIO_PROGRESS_THRESHOLD_BYTES = 5 * 1024 * 1024;

export type AudioPlayerState =
    | "downloading"
    | "ready"
    | "loading"
    | "playing"
    | "paused"
    | "error"
    | "unsupported";

const AUDIO_MIME_BY_EXTENSION: Record<string, string> = {
    mp3: "audio/mpeg",
    m4a: "audio/mp4",
    ogg: "audio/ogg",
    oga: "audio/ogg",
    opus: "audio/ogg",
    wav: "audio/wav",
    aac: "audio/aac",
    webm: "audio/webm",
    flac: "audio/flac",
    amr: "audio/amr",
    aiff: "audio/aiff",
    aif: "audio/aiff",
};

const AUDIO_MIME_ALIASES: Record<string, string[]> = {
    "audio/m4a": ["audio/mp4"],
    "audio/x-m4a": ["audio/mp4"],
    "audio/x-wav": ["audio/wav"],
    "audio/wave": ["audio/wav"],
    "audio/x-flac": ["audio/flac"],
    "audio/x-aac": ["audio/aac"],
    "audio/opus": ["audio/ogg"],
};

function normalizedMime(attachment: ConversationAttachment): string {
    const mime = (attachment.mime ?? "").split(";")[0]?.trim().toLowerCase() ?? "";
    if (mime !== "" && mime !== "application/octet-stream") return mime;
    const extension = fileExtension(attachment.name ?? "");
    return AUDIO_MIME_BY_EXTENSION[extension] ?? "";
}

function browserSupportsAudio(attachment: ConversationAttachment): boolean {
    const mime = normalizedMime(attachment);
    if (mime === "") return true;
    if (typeof document === "undefined") return true;
    const probe = document.createElement("audio");
    if (typeof probe.canPlayType !== "function") return true;
    if (probe.canPlayType(mime) !== "") return true;
    const aliases = AUDIO_MIME_ALIASES[mime] ?? [];
    return aliases.some((alias) => probe.canPlayType(alias) !== "");
}

function transcriptFields(attachment: ConversationAttachment) {
    return {
        kind: attachment.kind,
        mime: attachment.mime,
        media_state: attachment.mediaState,
        dangerous: attachment.dangerous,
        transcription_status: attachment.transcriptionStatus,
        transcription_text: attachment.transcriptionText,
    };
}

function isNotSupportedError(error: unknown): boolean {
    return (
        typeof error === "object" &&
        error !== null &&
        (error as { name?: unknown }).name === "NotSupportedError"
    );
}

function isAbortError(error: unknown): boolean {
    return (
        typeof error === "object" &&
        error !== null &&
        (error as { name?: unknown }).name === "AbortError"
    );
}

function stopMediaElement(audio: HTMLAudioElement | null): void {
    if (audio === null) return;
    try {
        audio.pause();
    } catch {
        return;
    }
}

function IconPlay({ size = 16 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="M8 5.5v13l11-6.5-11-6.5Z" />
        </SofaIcon>
    );
}

function IconPause({ size = 16 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="M8 5.5v13" />
            <path d="M16 5.5v13" />
        </SofaIcon>
    );
}

function IconVoice({ size = 14 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <rect x="9" y="3" width="6" height="11" rx="3" />
            <path d="M5.5 11.5a6.5 6.5 0 0 0 13 0" />
            <path d="M12 18v3" />
        </SofaIcon>
    );
}

function IconAudio({ size = 14 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="M4 10v4" />
            <path d="M8 7v10" />
            <path d="M12 4v16" />
            <path d="M16 7v10" />
            <path d="M20 10v4" />
        </SofaIcon>
    );
}

function IconDownload({ size = 14 }: { size?: number }) {
    return (
        <SofaIcon size={size} aria-hidden="true">
            <path d="M12 4v11" />
            <path d="m7.5 10.5 4.5 4.5 4.5-4.5" />
            <path d="M5 19.5h14" />
        </SofaIcon>
    );
}

export type AudioAttachmentProps = {
    attachment: ConversationAttachment;
    orgId: string;
    conversationId: string;
};

export function AudioAttachment({ attachment, orgId, conversationId }: AudioAttachmentProps) {
    const { translate: t, locale } = useI18n();
    const playerId = useId();
    const transcriptId = `${playerId}-transcript`;
    const audioRef = useRef<HTMLAudioElement | null>(null);
    const transcriptRef = useRef<HTMLParagraphElement | null>(null);
    const autoPlayRef = useRef(false);
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const pending = attachment.mediaState === "pending";
    const formatSupported = useMemo(
        () => browserSupportsAudio(attachment),
        [attachment.mime, attachment.name],
    );
    const [playerState, setPlayerState] = useState<AudioPlayerState>(() => {
        if (pending) return "downloading";
        if (!validId) return "error";
        return formatSupported ? "ready" : "unsupported";
    });
    const [currentMs, setCurrentMs] = useState(0);
    const [totalMs, setTotalMs] = useState<number | null>(attachment.durationMs ?? null);
    const [downloading, setDownloading] = useState(false);
    const [downloadFailed, setDownloadFailed] = useState(false);
    const [expanded, setExpanded] = useState(false);
    const [measuredOverflow, setMeasuredOverflow] = useState(false);

    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        enabled: validId && !pending,
        manual: true,
    });

    useEffect(() => {
        setPlayerState((current) => {
            if (pending) return "downloading";
            if (!validId) return "error";
            if (!formatSupported) return "unsupported";
            if (current === "downloading" || current === "unsupported") return "ready";
            return current;
        });
    }, [pending, validId, formatSupported]);

    useEffect(() => {
        if (attachment.durationMs === null || attachment.durationMs === undefined) return;
        setTotalMs((current) => (current === null ? attachment.durationMs ?? null : current));
    }, [attachment.durationMs]);

    const beginPlayback = useCallback(async () => {
        const audio = audioRef.current;
        if (audio === null) return;
        audioSession.acquire(playerId);
        try {
            const result = audio.play();
            if (result !== undefined && typeof result.then === "function") {
                await result;
            }
            setPlayerState("playing");
        } catch (error: unknown) {
            if (isAbortError(error)) return;
            audioSession.release(playerId);
            setPlayerState(isNotSupportedError(error) ? "unsupported" : "error");
        }
    }, [playerId]);

    useEffect(() => {
        if (source.status !== "ready" || source.url === null) return;
        const audio = audioRef.current;
        if (audio === null) return;
        if (audio.getAttribute("src") !== source.url) {
            audio.src = source.url;
        }
        if (!autoPlayRef.current) return;
        autoPlayRef.current = false;
        void beginPlayback();
    }, [source.status, source.url, beginPlayback]);

    useEffect(() => {
        if (source.status !== "error") return;
        if (pending || !validId) return;
        autoPlayRef.current = false;
        setPlayerState((current) => (current === "loading" ? "error" : current));
    }, [source.status, pending, validId]);

    useEffect(() => {
        return audioSession.subscribe((activeId, previousId) => {
            if (previousId !== playerId || activeId === playerId) return;
            stopMediaElement(audioRef.current);
            setPlayerState((current) => (current === "playing" ? "paused" : current));
        });
    }, [playerId]);

    useEffect(() => {
        const audio = audioRef.current;
        return () => {
            audioSession.release(playerId);
            if (audio === null || audio.getAttribute("src") === null) return;
            try {
                audio.pause();
                audio.removeAttribute("src");
            } catch {
                return;
            }
        };
    }, [playerId]);

    const toggle = () => {
        if (playerState === "playing") {
            stopMediaElement(audioRef.current);
            audioSession.release(playerId);
            setPlayerState("paused");
            return;
        }
        if (playerState === "loading" || playerState === "downloading") return;
        if (playerState === "error" || playerState === "unsupported") return;
        if (source.status === "ready" && source.url !== null) {
            const audio = audioRef.current;
            if (audio === null) return;
            if (audio.getAttribute("src") !== source.url) audio.src = source.url;
            void beginPlayback();
            return;
        }
        autoPlayRef.current = true;
        setPlayerState("loading");
        source.load();
    };

    const retry = () => {
        setCurrentMs(0);
        setDownloadFailed(false);
        if (source.status === "ready" && source.url !== null) {
            autoPlayRef.current = false;
            setPlayerState("loading");
            const audio = audioRef.current;
            if (audio === null) return;
            audio.src = source.url;
            void beginPlayback();
            return;
        }
        autoPlayRef.current = true;
        setPlayerState("loading");
        source.retry();
    };

    const download = async () => {
        if (downloading || !validId) return;
        setDownloading(true);
        setDownloadFailed(false);
        try {
            await downloadAttachment(orgId, conversationId, attachment.id, nameOf(attachment, t));
        } catch {
            setDownloadFailed(true);
        } finally {
            setDownloading(false);
        }
    };

    const fields = transcriptFields(attachment);
    const transcriptState = transcriptStateOf(fields);
    const transcriptText = transcriptTextOf(fields) ?? "";
    const explicitOverflow = transcriptText.split("\n").length > 6;
    const needsToggle = transcriptState === "ok" && (measuredOverflow || explicitOverflow);

    useEffect(() => {
        if (transcriptState !== "ok") {
            setMeasuredOverflow(false);
            return;
        }
        if (expanded) return;
        const element = transcriptRef.current;
        if (element === null) {
            setMeasuredOverflow(false);
            return;
        }
        const measure = () => {
            const overflow = element.scrollHeight > element.clientHeight + 1;
            setMeasuredOverflow(overflow);
        };
        measure();
        globalThis.addEventListener("resize", measure);
        return () => globalThis.removeEventListener("resize", measure);
    }, [transcriptText, transcriptState, expanded]);

    const progressTotal =
        source.progress?.total ??
        (attachment.sizeBytes !== null && attachment.sizeBytes !== undefined && attachment.sizeBytes > 0
            ? attachment.sizeBytes
            : null);
    const loadedBytes = source.progress?.loaded ?? 0;
    const percent =
        progressTotal !== null && progressTotal > 0
            ? Math.min(100, Math.max(0, Math.round((loadedBytes / progressTotal) * 100)))
            : null;
    const largeTransfer = (progressTotal ?? 0) > AUDIO_PROGRESS_THRESHOLD_BYTES;
    const showTransferPercent = playerState === "loading" && largeTransfer && percent !== null;

    const durationMs = totalMs !== null && totalMs > 0 ? totalMs : (attachment.durationMs ?? 0);
    const safeCurrent = durationMs > 0 ? Math.min(currentMs, durationMs) : currentMs;
    const seekPercent = durationMs > 0 ? Math.min(100, Math.max(0, (safeCurrent / durationMs) * 100)) : 0;
    const seekDisabled =
        durationMs <= 0 || (playerState !== "ready" && playerState !== "paused" && playerState !== "playing");
    const voice = attachment.voice === true;
    const kindLabel = voice
        ? mediaBadgeLabel("voice", locale)
        : mediaKindLabel("audio", locale);
    const forwardLabel = attachment.forwarded === true ? mediaBadgeLabel("forwarded", locale) : "";
    const playerLabel = forwardLabel === "" ? kindLabel : `${kindLabel} · ${forwardLabel}`;
    const stateLabel = audioPlayerStateLabel(playerState, locale);
    const actionLabel =
        playerState === "playing"
            ? audioPlayerActionLabel("pause", locale)
            : playerState === "downloading"
              ? audioPlayerStateLabel("downloading", locale)
              : playerState === "loading"
                ? audioPlayerStateLabel("loading", locale)
                : playerState === "unsupported"
                  ? audioPlayerStateLabel("unsupported", locale)
                  : audioPlayerActionLabel("play", locale);
    const toggleDisabled =
        pending ||
        !validId ||
        playerState === "downloading" ||
        playerState === "loading" ||
        playerState === "error" ||
        playerState === "unsupported";
    const timeLabel =
        durationMs > 0 || currentMs > 0
            ? audioPlayerPositionLabel(safeCurrent, durationMs > 0 ? durationMs : null, locale)
            : "0:00";
    const displayStateLabel = showTransferPercent ? `${stateLabel} ${percent}%` : stateLabel;
    const seekStyle = { "--poph-audio-progress": `${seekPercent}%` } as CSSProperties;

    return (
        <li className="poph-audio-attachment">
            <div
                className="poph-audio-player"
                data-state={playerState}
                role="group"
                aria-label={playerLabel}
                title={playerLabel}
            >
                <button
                    type="button"
                    className="poph-audio-player__toggle"
                    aria-label={actionLabel}
                    aria-pressed={playerState === "playing"}
                    disabled={toggleDisabled}
                    onClick={toggle}
                >
                    {playerState === "downloading" || playerState === "loading" ? (
                        <span className="poph-audio-player__spinner" aria-hidden="true" />
                    ) : playerState === "playing" ? (
                        <IconPause />
                    ) : (
                        <IconPlay />
                    )}
                </button>
                <div className="poph-audio-player__body">
                    <div className="poph-audio-player__meta">
                        <span className="poph-audio-player__kind" aria-hidden="true">
                            {voice ? <IconVoice /> : <IconAudio />}
                        </span>
                        <span className="poph-audio-player__time">{timeLabel}</span>
                        {playerState !== "error" && playerState !== "unsupported" && (
                            <span className="poph-audio-player__state" role="status" aria-live="polite">
                                {displayStateLabel}
                            </span>
                        )}
                    </div>
                    <input
                        type="range"
                        className="poph-audio-player__seek"
                        aria-label={t("conversation.media.player.seek")}
                        aria-valuetext={
                            durationMs > 0
                                ? audioPlayerPositionLabel(safeCurrent, durationMs, locale)
                                : undefined
                        }
                        min={0}
                        max={durationMs > 0 ? durationMs : 1}
                        step={100}
                        value={Math.round(safeCurrent)}
                        disabled={seekDisabled}
                        style={seekStyle}
                        onChange={(event) => {
                            const next = Number(event.target.value);
                            if (!Number.isFinite(next)) return;
                            const audio = audioRef.current;
                            if (audio !== null) {
                                try {
                                    audio.currentTime = next / 1000;
                                } catch {
                                    setCurrentMs(next);
                                }
                            }
                            setCurrentMs(next);
                        }}
                    />
                </div>
                <audio
                    ref={audioRef}
                    className="poph-audio-player__audio"
                    hidden
                    preload="none"
                    onTimeUpdate={(event) => {
                        const seconds = event.currentTarget.currentTime;
                        if (Number.isFinite(seconds) && seconds >= 0) {
                            setCurrentMs(seconds * 1000);
                        }
                    }}
                    onLoadedMetadata={(event) => {
                        const seconds = event.currentTarget.duration;
                        if (Number.isFinite(seconds) && seconds > 0) {
                            setTotalMs(Math.round(seconds * 1000));
                        }
                    }}
                    onDurationChange={(event) => {
                        const seconds = event.currentTarget.duration;
                        if (Number.isFinite(seconds) && seconds > 0) {
                            setTotalMs(Math.round(seconds * 1000));
                        }
                    }}
                    onPlay={() => setPlayerState("playing")}
                    onPause={(event) => {
                        if (event.currentTarget.ended) return;
                        setPlayerState((current) => (current === "playing" ? "paused" : current));
                    }}
                    onEnded={() => {
                        audioSession.release(playerId);
                        setCurrentMs(0);
                        setPlayerState((current) => (current === "playing" ? "ready" : current));
                    }}
                    onError={(event) => {
                        const code = event.currentTarget.error?.code;
                        if (code === 1) return;
                        audioSession.release(playerId);
                        setPlayerState(code === 2 || code === undefined ? "error" : "unsupported");
                    }}
                />
            </div>
            {playerState === "error" && (
                <div className="poph-audio-player__notice poph-audio-player__notice--error" role="alert">
                    <span>{audioPlayerStateLabel("error", locale)}</span>
                    <SofaButton variant="subtle" size="sm" onClick={retry}>
                        {audioPlayerActionLabel("retry", locale)}
                    </SofaButton>
                </div>
            )}
            {playerState === "unsupported" && (
                <div className="poph-audio-player__notice" role="status">
                    <span>{audioPlayerStateLabel("unsupported", locale)}</span>
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconDownload />}
                        loading={downloading}
                        disabled={!validId}
                        onClick={() => void download()}
                    >
                        {audioPlayerActionLabel("download", locale)}
                    </SofaButton>
                    {downloadFailed && (
                        <span className="poph-audio-player__notice-error" role="alert">
                            {t("conversation.files.downloadFailed", { name: nameOf(attachment, t) })}
                        </span>
                    )}
                </div>
            )}
            {!pending && (
                <div className="poph-audio-transcript">
                    <div className="poph-audio-transcript__head">
                        <span className="poph-audio-transcript__label">
                            {t("conversation.media.transcription.label")}
                        </span>
                        <span className="poph-audio-transcript__badges">
                            {voice && (
                                <span className="poph-audio-transcript__badge">{kindLabel}</span>
                            )}
                            {forwardLabel !== "" && (
                                <span className="poph-audio-transcript__badge">{forwardLabel}</span>
                            )}
                        </span>
                    </div>
                    {transcriptState === "ok" ? (
                        <>
                            <p
                                ref={transcriptRef}
                                id={transcriptId}
                                className={`poph-audio-transcript__text${
                                    expanded ? " poph-audio-transcript__text--expanded" : " poph-audio-transcript__text--clamped"
                                }`}
                            >
                                {transcriptText}
                            </p>
                            {needsToggle && (
                                <button
                                    type="button"
                                    className="poph-audio-transcript__toggle"
                                    aria-expanded={expanded}
                                    aria-controls={transcriptId}
                                    onClick={() => setExpanded((value) => !value)}
                                >
                                    {t(
                                        expanded
                                            ? "conversation.media.transcription.showLess"
                                            : "conversation.media.transcription.showMore",
                                    )}
                                </button>
                            )}
                        </>
                    ) : (
                        <p
                            className={`poph-audio-transcript__status poph-audio-transcript__status--${transcriptState}`}
                            role={transcriptState === "pending" ? "status" : undefined}
                            aria-live={transcriptState === "pending" ? "polite" : undefined}
                        >
                            {transcriptStateLabel(transcriptState, locale)}
                        </p>
                    )}
                </div>
            )}
        </li>
    );
}

function nameOf(
    attachment: ConversationAttachment,
    t: ReturnType<typeof useI18n>["translate"],
): string {
    return attachment.name ?? t("conversation.attachmentName");
}

export function isPlayableAudioAttachment(attachment: ConversationAttachment): boolean {
    return isAudioAttachment({ kind: attachment.kind, mime: attachment.mime });
}
