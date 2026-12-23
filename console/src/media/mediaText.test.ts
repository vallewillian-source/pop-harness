import { describe, expect, it } from "vitest";
import {
    UNSUPPORTED_HISTORY_TEXTS,
    audioPlayerActionLabel,
    audioPlayerPositionLabel,
    audioPlayerStateLabel,
    dangerousFileWarning,
    extractionReasonLabel,
    formatDurationMs,
    isUnsupportedHistoryText,
    mediaBadgeLabel,
    mediaKindLabel,
    mediaReasonLabel,
    mediaStateLabel,
    messagePreviewText,
    sendUnconfirmedLabel,
    transcriptStateLabel,
    translateUnsupportedText,
    unsupportedContentKeyForText,
} from "./mediaText";

describe("unsupported history texts", () => {
    it("recognises each of the nine exact sentences", () => {
        expect(Object.keys(UNSUPPORTED_HISTORY_TEXTS)).toHaveLength(9);
        for (const [key, sentence] of Object.entries(UNSUPPORTED_HISTORY_TEXTS)) {
            expect(unsupportedContentKeyForText(sentence)).toBe(key);
            expect(isUnsupportedHistoryText(sentence)).toBe(true);
        }
    });

    it("requires exact equality", () => {
        const audio = UNSUPPORTED_HISTORY_TEXTS.audio;
        expect(unsupportedContentKeyForText(`${audio} `)).toBeNull();
        expect(unsupportedContentKeyForText(audio.toUpperCase())).toBeNull();
        expect(unsupportedContentKeyForText("hello")).toBeNull();
        expect(unsupportedContentKeyForText(null)).toBeNull();
        expect(unsupportedContentKeyForText(undefined)).toBeNull();
    });

    it("translates the nine sentences in both locales", () => {
        expect(translateUnsupportedText(UNSUPPORTED_HISTORY_TEXTS.audio, "pt-BR")).toBe(
            "[O cliente enviou um áudio, que o sistema não consegue abrir]",
        );
        expect(translateUnsupportedText(UNSUPPORTED_HISTORY_TEXTS.file_too_large, "pt-BR")).toBe(
            "[O cliente enviou um arquivo acima do limite de tamanho, que o sistema não consegue abrir]",
        );
        expect(translateUnsupportedText(UNSUPPORTED_HISTORY_TEXTS.poll, "en-US")).toBe(
            UNSUPPORTED_HISTORY_TEXTS.poll,
        );
        expect(translateUnsupportedText("not a legacy sentence", "pt-BR")).toBeNull();
    });
});

describe("formatDurationMs", () => {
    it("formats m:ss with rounding to the nearest second", () => {
        expect(formatDurationMs(0)).toBe("0:00");
        expect(formatDurationMs(42_000)).toBe("0:42");
        expect(formatDurationMs(42_499)).toBe("0:42");
        expect(formatDurationMs(42_500)).toBe("0:43");
        expect(formatDurationMs(121_000)).toBe("2:01");
        expect(formatDurationMs(600_000)).toBe("10:00");
    });

    it("formats hours as h:mm:ss", () => {
        expect(formatDurationMs(3_723_000)).toBe("1:02:03");
    });

    it("returns an empty string for absent or invalid durations", () => {
        expect(formatDurationMs(null)).toBe("");
        expect(formatDurationMs(undefined)).toBe("");
        expect(formatDurationMs(-1)).toBe("");
        expect(formatDurationMs(Number.NaN)).toBe("");
        expect(formatDurationMs(Number.POSITIVE_INFINITY)).toBe("");
    });
});

describe("mediaKindLabel", () => {
    it("names each kind in both locales", () => {
        expect(mediaKindLabel("image", "pt-BR")).toBe("Foto");
        expect(mediaKindLabel("audio", "en-US")).toBe("Audio");
        expect(mediaKindLabel("video", "pt-BR")).toBe("Vídeo");
        expect(mediaKindLabel("sticker", "en-US")).toBe("Sticker");
        expect(mediaKindLabel("document", "pt-BR")).toBe("Documento");
        expect(mediaKindLabel("unknown_kind", "en-US")).toBe("File");
        expect(mediaKindLabel(null, "pt-BR")).toBe("Arquivo");
        expect(mediaKindLabel(undefined, "en-US")).toBe("File");
    });
});

describe("messagePreviewText", () => {
    it("prefers a caption over every media fallback", () => {
        expect(
            messagePreviewText(
                {
                    text: "look at this",
                    media: { kind: "audio", duration_ms: 42_000, transcription: "spoken" },
                },
                "pt-BR",
            ),
        ).toBe("look at this");
    });

    it("shows the transcription when there is no caption", () => {
        expect(
            messagePreviewText(
                {
                    text: "",
                    media: { kind: "audio", duration_ms: 42_000, transcription: "spoken text" },
                },
                "en-US",
            ),
        ).toBe("spoken text");
    });

    it("describes the media kind when there is no text", () => {
        expect(messagePreviewText({ text: null, media: { kind: "image" } }, "pt-BR")).toBe("Foto");
        expect(
            messagePreviewText({ text: null, media: { kind: "audio", duration_ms: 42_000 } }, "pt-BR"),
        ).toBe("Áudio 0:42");
        expect(messagePreviewText({ text: null, media: { kind: "audio" } }, "en-US")).toBe("Audio");
        expect(
            messagePreviewText({ text: null, media: { kind: "video", duration_ms: 121_000 } }, "en-US"),
        ).toBe("Video 2:01");
        expect(messagePreviewText({ text: null, media: { kind: "sticker" } }, "pt-BR")).toBe(
            "Figurinha",
        );
        expect(
            messagePreviewText(
                { text: null, media: { kind: "document", name: "report.pdf" } },
                "pt-BR",
            ),
        ).toBe("Documento: report.pdf");
        expect(messagePreviewText({ text: null, media: { kind: "document" } }, "en-US")).toBe(
            "Document",
        );
    });

    it("translates a legacy sentence instead of describing absent media", () => {
        expect(
            messagePreviewText({ text: UNSUPPORTED_HISTORY_TEXTS.contact }, "pt-BR"),
        ).toBe("[O cliente enviou um contato, que o sistema não consegue abrir]");
        expect(messagePreviewText({ text: UNSUPPORTED_HISTORY_TEXTS.audio }, "pt-BR")).toBe("Áudio");
        expect(messagePreviewText({ text: UNSUPPORTED_HISTORY_TEXTS.file_too_large }, "en-US")).toBe(
            "File",
        );
    });

    it("returns an empty string without text or media", () => {
        expect(messagePreviewText({ text: null }, "pt-BR")).toBe("");
        expect(messagePreviewText({ text: "   ", media: null }, "en-US")).toBe("");
    });
});

describe("media state labels", () => {
    it("names the player states and actions", () => {
        expect(audioPlayerStateLabel("downloading", "pt-BR")).toBe("Baixando");
        expect(audioPlayerStateLabel("ready", "en-US")).toBe("Ready");
        expect(audioPlayerStateLabel("loading", "pt-BR")).toBe("Carregando");
        expect(audioPlayerStateLabel("playing", "pt-BR")).toBe("Tocando");
        expect(audioPlayerStateLabel("paused", "en-US")).toBe("Paused");
        expect(audioPlayerStateLabel("error", "pt-BR")).toBe("Erro ao carregar o áudio");
        expect(audioPlayerStateLabel("unsupported", "pt-BR")).toBe("Formato não suportado");
        expect(audioPlayerStateLabel("transcribing", "en-US")).toBe("Transcribing…");
        expect(audioPlayerActionLabel("retry", "pt-BR")).toBe("Tentar de novo");
        expect(audioPlayerActionLabel("download", "en-US")).toBe("Download");
        expect(audioPlayerPositionLabel(12_000, 42_000, "pt-BR")).toBe("0:12 de 0:42");
    });

    it("names the transcript states", () => {
        expect(transcriptStateLabel("pending", "pt-BR")).toBe("Transcrevendo…");
        expect(transcriptStateLabel("ok", "en-US")).toBe("Transcription");
        expect(transcriptStateLabel("failed", "pt-BR")).toBe("Transcrição indisponível");
        expect(transcriptStateLabel("too_long", "pt-BR")).toBe(
            "Áudio com mais de 2 minutos: sem transcrição",
        );
        expect(transcriptStateLabel("none", "en-US")).toBe("No transcription");
        expect(transcriptStateLabel("empty", "pt-BR")).toBe("Sem fala identificada");
    });

    it("names download cards, reasons, extraction reasons and badges", () => {
        expect(mediaStateLabel("pending", "en-US")).toBe("Downloading file…");
        expect(mediaStateLabel("failed", "pt-BR")).toBe("Não foi possível baixar o arquivo");
        expect(mediaReasonLabel("expired", "pt-BR")).toBe("O arquivo expirou no WhatsApp");
        expect(mediaReasonLabel("storage_low", "en-US")).toBe(
            "Not enough disk space to download the file",
        );
        expect(mediaReasonLabel("unknown_reason", "en-US")).toBe("Could not download the file");
        expect(extractionReasonLabel("password", "pt-BR")).toBe(
            "Arquivo com senha: o conteúdo não foi lido",
        );
        expect(extractionReasonLabel("damaged", "en-US")).toBe(
            "Damaged file: content was not read",
        );
        expect(extractionReasonLabel(null, "pt-BR")).toBe("Não foi possível ler o arquivo");
        expect(dangerousFileWarning("pt-BR")).toBe("Este tipo de arquivo pode ser perigoso");
        expect(sendUnconfirmedLabel("en-US")).toBe("Send not confirmed");
        expect(mediaBadgeLabel("voice", "pt-BR")).toBe("Nota de voz");
        expect(mediaBadgeLabel("forwarded", "en-US")).toBe("Forwarded");
    });
});
