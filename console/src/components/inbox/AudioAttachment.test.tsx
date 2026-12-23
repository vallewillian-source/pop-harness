import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../../api/client";
import type { ConversationAttachment } from "../../api/conversation";
import { clearAttachmentSources } from "../../hooks/useAttachmentSource";
import { forceLocale } from "../../i18n";
import { audioSession } from "../../media/audioSession";
import { FakeServer } from "../../testing/server";
import {
    AUDIO_PROGRESS_THRESHOLD_BYTES,
    AudioAttachment,
} from "./AudioAttachment";

function attachment(overrides: Partial<ConversationAttachment> = {}): ConversationAttachment {
    return {
        id: "att_audio",
        name: "voice.ogg",
        url: null,
        mime: "audio/ogg",
        sizeBytes: 42_000,
        mediaState: "ready",
        kind: "audio",
        voice: false,
        forwarded: false,
        dangerous: false,
        durationMs: 42_000,
        transcriptionStatus: "ok",
        transcriptionText: "Hello from the voice note",
        ...overrides,
    };
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;
let played: HTMLAudioElement[] = [];
let paused: HTMLAudioElement[] = [];

beforeEach(() => {
    forceLocale("en-US");
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:audio-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    played = [];
    paused = [];
    vi.spyOn(HTMLMediaElement.prototype, "canPlayType").mockImplementation((type) =>
        type === "audio/amr" ? "" : "maybe",
    );
    vi.spyOn(HTMLMediaElement.prototype, "play").mockImplementation(function play(
        this: HTMLAudioElement,
    ) {
        played.push(this);
        this.dispatchEvent(new Event("play"));
        return Promise.resolve();
    });
    vi.spyOn(HTMLMediaElement.prototype, "pause").mockImplementation(function pause(
        this: HTMLAudioElement,
    ) {
        paused.push(this);
    });
    setToken("poph_test_token");
    clearAttachmentSources();
    audioSession.stopAll();
});

afterEach(() => {
    audioSession.stopAll();
    clearAttachmentSources();
    setToken(null);
    forceLocale("en-US");
});

function audioServer(
    options: { fail?: () => boolean; text?: string; headers?: Record<string, string> } = {},
) {
    return new FakeServer()
        .respond("GET", "/attachments/", () => {
            if (options.fail?.()) {
                return { status: 500, body: { code: "storage", message: "failed" } };
            }
            return {
                status: 200,
                text: options.text ?? "audio-bytes",
                headers: options.headers ?? { "content-type": "audio/ogg" },
            };
        })
        .install();
}

function renderPlayer(
    overrides: Partial<ConversationAttachment> = {},
    options: { conversationId?: string; orgId?: string } = {},
) {
    return render(
        <ul>
            <AudioAttachment
                attachment={attachment(overrides)}
                orgId={options.orgId ?? "org_1"}
                conversationId={options.conversationId ?? "conv_1"}
            />
        </ul>,
    );
}

describe("AudioAttachment", () => {
    it("shows the ready player without fetching until the user plays", async () => {
        const server = audioServer();
        const { container } = renderPlayer({ voice: true, forwarded: true });

        expect(server.callsFor("GET", "/attachments/att_audio")).toHaveLength(0);
        expect(screen.getByRole("group", { name: "Voice message · Forwarded" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Play" })).toBeEnabled();
        expect(screen.getByRole("slider", { name: "Audio progress" })).toBeInTheDocument();
        expect(screen.getByText("Ready")).toBeInTheDocument();
        expect(screen.getByText("0:00 of 0:42")).toBeInTheDocument();
        expect(screen.getByText("Transcription")).toBeInTheDocument();
        expect(screen.getByText("Hello from the voice note")).toBeInTheDocument();

        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "Play" }));

        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
        expect(screen.getByRole("button", { name: "Pause" })).toBeInTheDocument();
        const calls = server.callsFor("GET", "/attachments/att_audio");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.headers["authorization"]).toBe("Bearer poph_test_token");
        const audio = container.querySelector("audio") as HTMLAudioElement;
        expect(audio.getAttribute("src")).toMatch(/^blob:audio-/);
        expect(audio).not.toHaveAttribute("controls");
        expect(played).toHaveLength(1);
    });

    it("toggles with the keyboard and updates the position and seek values", async () => {
        audioServer();
        const { container } = renderPlayer();
        const user = userEvent.setup();
        const toggle = screen.getByRole("button", { name: "Play" });

        toggle.focus();
        await user.keyboard(" ");
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());

        const audio = container.querySelector("audio") as HTMLAudioElement;
        Object.defineProperty(audio, "currentTime", { configurable: true, value: 12 });
        fireEvent.timeUpdate(audio);
        expect(screen.getByText("0:12 of 0:42")).toBeInTheDocument();
        expect(screen.getByRole("slider", { name: "Audio progress" })).toHaveAttribute(
            "aria-valuetext",
            "0:12 of 0:42",
        );

        fireEvent.change(screen.getByRole("slider", { name: "Audio progress" }), {
            target: { value: "21000" },
        });
        expect(screen.getByText("0:21 of 0:42")).toBeInTheDocument();

        await user.keyboard("{Enter}");
        await waitFor(() => expect(screen.getByText("Paused")).toBeInTheDocument());
        expect(screen.getByRole("button", { name: "Play" })).toBeInTheDocument();
        expect(paused.length).toBeGreaterThan(0);
    });

    it("uses a different icon for voice notes and common audio", () => {
        audioServer();
        const first = renderPlayer({ voice: true });
        const voiceIcon = first.container.querySelector(".poph-audio-player__kind")?.innerHTML;
        first.unmount();
        const second = renderPlayer({ voice: false });
        const audioIcon = second.container.querySelector(".poph-audio-player__kind")?.innerHTML;
        expect(voiceIcon).toBeTruthy();
        expect(audioIcon).toBeTruthy();
        expect(voiceIcon).not.toBe(audioIcon);
        expect(screen.getByRole("group", { name: "Audio" })).toBeInTheDocument();
    });

    it("shows each transcription state below the player", async () => {
        audioServer();
        const { rerender } = renderPlayer({ transcriptionStatus: "pending", transcriptionText: null });
        expect(screen.getByText("Transcribing…")).toBeInTheDocument();

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({
                        transcriptionStatus: "too_long",
                        transcriptionText: null,
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(
            screen.getByText("Audio longer than 2 minutes: no transcription"),
        ).toBeInTheDocument();

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({ transcriptionStatus: "failed", transcriptionText: null })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(screen.getByText("Transcription unavailable")).toBeInTheDocument();

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({ transcriptionStatus: "empty", transcriptionText: null })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(screen.getByText("No speech identified")).toBeInTheDocument();

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({ transcriptionStatus: "disabled", transcriptionText: null })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(screen.getByText("Transcription disabled")).toBeInTheDocument();

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({
                        transcriptionStatus: "unsupported",
                        transcriptionText: null,
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(screen.getByText("Format without transcription")).toBeInTheDocument();

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({ transcriptionStatus: "none", transcriptionText: null })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(screen.getByText("No transcription")).toBeInTheDocument();
    });

    it("collapses a long transcription behind Show more and keeps it selectable", async () => {
        audioServer();
        const longText = Array.from({ length: 8 }, (_, index) => `Line ${index + 1}`).join("\n");
        const { container } = renderPlayer({
            transcriptionStatus: "ok",
            transcriptionText: longText,
        });

        const text = screen.getByText(/Line 1/);
        expect(text.className).toContain("poph-audio-transcript__text--clamped");
        const user = userEvent.setup();
        const toggle = screen.getByRole("button", { name: "Show more" });
        expect(toggle).toHaveAttribute("aria-expanded", "false");
        expect(toggle).toHaveAttribute("aria-controls", text.id);
        await user.click(toggle);
        expect(screen.getByRole("button", { name: "Show less" })).toHaveAttribute(
            "aria-expanded",
            "true",
        );
        expect(container.querySelector(".poph-audio-transcript__text--expanded")).not.toBeNull();
    });

    it("does not show Show more for a short transcription", () => {
        audioServer();
        renderPlayer();
        expect(screen.queryByRole("button", { name: "Show more" })).toBeNull();
    });

    it("shows the downloading state until the media is ready", async () => {
        audioServer();
        const { rerender } = renderPlayer({ mediaState: "pending" });
        expect(screen.getByText("Downloading")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Downloading" })).toBeDisabled();
        expect(screen.queryByText("No transcription")).toBeNull();

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({ mediaState: "ready" })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(screen.getByText("Ready")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Play" })).toBeEnabled();
    });

    it("shows an error with Try again and retries the fetch", async () => {
        let fail = true;
        const server = audioServer({ fail: () => fail });
        const user = userEvent.setup();
        renderPlayer();

        await user.click(screen.getByRole("button", { name: "Play" }));
        expect(await screen.findByRole("alert")).toHaveTextContent("Could not load the audio");
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
        expect(server.callsFor("GET", "/attachments/att_audio")).toHaveLength(1);

        fail = false;
        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
        expect(server.callsFor("GET", "/attachments/att_audio")).toHaveLength(2);
    });

    it("shows Unsupported format with Download for a format the browser cannot play", async () => {
        const server = audioServer();
        const clicks: Array<{ href: string; download: string }> = [];
        vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function capture(
            this: HTMLAnchorElement,
        ) {
            clicks.push({ href: this.href, download: this.download });
        });
        const user = userEvent.setup();
        renderPlayer({ name: "call.amr", mime: "audio/amr" });

        expect(screen.getByText("Unsupported format")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Play" })).toBeNull();
        expect(server.callsFor("GET", "/attachments/att_audio")).toHaveLength(0);

        await user.click(screen.getByRole("button", { name: "Download" }));
        await waitFor(() => expect(server.callsFor("GET", "/attachments/att_audio")).toHaveLength(1));
        expect(clicks).toHaveLength(1);
        expect(clicks[0]?.download).toBe("call.amr");
    });

    it("plays only one audio at a time and pauses the previous one", async () => {
        audioServer();
        render(
            <ul>
                <AudioAttachment
                    attachment={attachment({ id: "att_a", name: "a.ogg" })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
                <AudioAttachment
                    attachment={attachment({ id: "att_b", name: "b.ogg" })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        const groups = screen.getAllByRole("group", { name: "Audio" });
        expect(groups).toHaveLength(2);
        const user = userEvent.setup();

        await user.click(within(groups[0]!).getByRole("button", { name: "Play" }));
        await waitFor(() =>
            expect(within(groups[0]!).getByText("Playing")).toBeInTheDocument(),
        );

        await user.click(within(groups[1]!).getByRole("button", { name: "Play" }));
        await waitFor(() =>
            expect(within(groups[1]!).getByText("Playing")).toBeInTheDocument(),
        );
        expect(within(groups[0]!).getByText("Paused")).toBeInTheDocument();
        expect(within(groups[0]!).getByRole("button", { name: "Play" })).toBeInTheDocument();
        expect(audioSession.activeId()).not.toBeNull();
    });

    it("shows transfer progress above 5 MB while loading", async () => {
        expect(AUDIO_PROGRESS_THRESHOLD_BYTES).toBe(5 * 1024 * 1024);
        const total = 6_000_000;
        const chunk = new Uint8Array(Math.round(total * 0.42));
        let controller: ReadableStreamDefaultController<Uint8Array> | null = null;
        const stream = new ReadableStream<Uint8Array>({
            start(inner) {
                controller = inner;
                inner.enqueue(chunk);
            },
        });
        new FakeServer()
            .respond("GET", "/attachments/att_audio", {
                status: 200,
                stream,
                headers: {
                    "content-type": "audio/ogg",
                    "content-length": String(total),
                },
            })
            .install();
        const user = userEvent.setup();
        renderPlayer({ sizeBytes: total });

        await user.click(screen.getByRole("button", { name: "Play" }));
        await waitFor(() => expect(screen.getByText("Loading 42%")).toBeInTheDocument());
        await act(async () => {
            controller?.close();
        });
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
    });

    it("keeps playing and the same audio element when the attachment updates", async () => {
        audioServer();
        const user = userEvent.setup();
        const { container, rerender } = renderPlayer({
            transcriptionStatus: "pending",
            transcriptionText: null,
        });
        await user.click(screen.getByRole("button", { name: "Play" }));
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
        const audio = container.querySelector("audio");
        expect(audio).not.toBeNull();
        expect(played).toHaveLength(1);

        rerender(
            <ul>
                <AudioAttachment
                    attachment={attachment({
                        transcriptionStatus: "ok",
                        transcriptionText: "Transcribed while playing",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );

        expect(screen.getByText("Playing")).toBeInTheDocument();
        expect(screen.getByText("Transcribed while playing")).toBeInTheDocument();
        expect(container.querySelector("audio")).toBe(audio);
        expect(played).toHaveLength(1);
        expect(paused).toHaveLength(0);
    });

    it("revokes the blob URL and stops playback on unmount", async () => {
        audioServer();
        const user = userEvent.setup();
        const view = renderPlayer();
        await user.click(screen.getByRole("button", { name: "Play" }));
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
        const audio = view.container.querySelector("audio");
        const url = audio?.getAttribute("src") ?? "";
        expect(url).toMatch(/^blob:audio-/);

        view.unmount();
        expect(revokeObjectURL).toHaveBeenCalledWith(url);
        expect(paused.length).toBeGreaterThan(0);
        expect(audioSession.activeId()).toBeNull();
    });

    it("refetches and revokes the old URL when the conversation changes", async () => {
        const server = audioServer();
        const view = renderPlayer();
        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "Play" }));
        await waitFor(() => expect(screen.getByText("Playing")).toBeInTheDocument());
        const firstUrl = view.container.querySelector("audio")?.getAttribute("src") ?? "";

        view.rerender(
            <ul>
                <AudioAttachment
                    key="conv_2"
                    attachment={attachment({ id: "att_audio_2" })}
                    orgId="org_1"
                    conversationId="conv_2"
                />
            </ul>,
        );
        await waitFor(() => expect(revokeObjectURL).toHaveBeenCalledWith(firstUrl));
        expect(audioSession.activeId()).toBeNull();
        expect(
            server.callsFor(
                "GET",
                "/orgs/org_1/conversations/conv_2/attachments/att_audio_2",
            ),
        ).toHaveLength(0);
        await user.click(screen.getByRole("button", { name: "Play" }));
        await waitFor(() =>
            expect(
                server.callsFor(
                    "GET",
                    "/orgs/org_1/conversations/conv_2/attachments/att_audio_2",
                ),
            ).toHaveLength(1),
        );
    });
});
