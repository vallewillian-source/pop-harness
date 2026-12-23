import { describe, expect, it } from "vitest";
import {
    canPlayAudio,
    isAudioAttachment,
    transcriptStateOf,
    transcriptTextOf,
} from "./transcriptState";

describe("transcriptStateOf", () => {
    it("uses a known server status as it is", () => {
        expect(transcriptStateOf({ transcription_status: "pending" })).toBe("pending");
        expect(transcriptStateOf({ transcription_status: "failed" })).toBe("failed");
        expect(transcriptStateOf({ transcription_status: "too_long" })).toBe("too_long");
        expect(transcriptStateOf({ transcription_status: "unsupported" })).toBe("unsupported");
        expect(transcriptStateOf({ transcription_status: "disabled" })).toBe("disabled");
        expect(transcriptStateOf({ transcription_status: "none" })).toBe("none");
    });

    it("turns an ok status without text into empty", () => {
        expect(transcriptStateOf({ transcription_status: "ok", transcription_text: "hello" })).toBe(
            "ok",
        );
        expect(transcriptStateOf({ transcription_status: "ok", transcription_text: "  " })).toBe(
            "empty",
        );
        expect(transcriptStateOf({ transcription_status: "ok", transcription_text: null })).toBe(
            "empty",
        );
    });

    it("derives the state from the text when an old server omits the fields", () => {
        expect(transcriptStateOf({})).toBe("none");
        expect(transcriptStateOf({ transcription_text: "hello" })).toBe("ok");
        expect(transcriptStateOf({ transcription_status: "future_state" })).toBe("none");
        expect(
            transcriptStateOf({
                transcription_status: "future_state",
                transcription_text: "hello",
            }),
        ).toBe("ok");
    });

    it("exposes the transcript text only for a ready transcript", () => {
        expect(
            transcriptTextOf({ transcription_status: "ok", transcription_text: " hello " }),
        ).toBe("hello");
        expect(
            transcriptTextOf({ transcription_status: "pending", transcription_text: "hello" }),
        ).toBeNull();
        expect(transcriptTextOf({})).toBeNull();
    });
});

describe("canPlayAudio", () => {
    it("accepts audio kind that is ready", () => {
        expect(canPlayAudio({ kind: "audio", media_state: "ready" })).toBe(true);
        expect(canPlayAudio({ kind: "audio" })).toBe(true);
    });

    it("falls back to the mime for attachments from an old server", () => {
        expect(canPlayAudio({ mime: "audio/ogg" })).toBe(true);
        expect(canPlayAudio({ mime: "audio/mpeg; charset=binary" })).toBe(true);
        expect(canPlayAudio({ mime: "image/png" })).toBe(false);
    });

    it("refuses pending, failed, dangerous and non audio attachments", () => {
        expect(canPlayAudio({ kind: "audio", media_state: "pending" })).toBe(false);
        expect(canPlayAudio({ kind: "audio", media_state: "failed" })).toBe(false);
        expect(canPlayAudio({ kind: "audio", media_state: "ready", dangerous: true })).toBe(false);
        expect(canPlayAudio({ kind: "video", media_state: "ready" })).toBe(false);
        expect(canPlayAudio({ kind: "document", mime: "audio/ogg" })).toBe(false);
    });
});

describe("isAudioAttachment", () => {
    it("prefers the declared kind over the mime", () => {
        expect(isAudioAttachment({ kind: "audio", mime: "application/octet-stream" })).toBe(true);
        expect(isAudioAttachment({ kind: "video", mime: "audio/ogg" })).toBe(false);
        expect(isAudioAttachment({ mime: "AUDIO/OGG" })).toBe(true);
        expect(isAudioAttachment({})).toBe(false);
    });
});
