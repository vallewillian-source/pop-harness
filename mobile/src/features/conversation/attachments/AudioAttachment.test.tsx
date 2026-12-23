jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("./audioPlayer", () => ({
    useAudioEngine: jest.fn(),
}));

import "../../../ui/testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { Dimensions } from "react-native";
import type { ConversationAttachment } from "@console/api/conversation";
import { configurePlatform } from "@console/platform";
import { useAudioEngine } from "./audioPlayer";
import {
    audioPlayerPositionLabel,
    audioPlayerStateLabel,
    transcriptStateLabel,
} from "@console/media/mediaText";
import { I18nProvider, setLocale } from "../../../i18n";
import {
    AUDIO_PLAYER_HEIGHT,
    AUDIO_PLAY_BUTTON_SIZE,
    AUDIO_PLAYER_MAX_WIDTH,
    AUDIO_PROGRESS_HEIGHT,
    AudioAttachment,
    TRANSCRIPT_COLLAPSE_LINES,
    transcriptVisualLineCount,
} from "./AudioAttachment";
import type { AudioEngine } from "./types";
import { controlBackground, darkTokens, lightTokens } from "../../../theme";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "../../../ui/testStyles";
import { renderWithTheme } from "../../../ui/testUtils";

const mockUseAudioEngine = useAudioEngine as jest.Mock;
const mockDownload = jest.fn();

function engine(overrides: Partial<AudioEngine> = {}): AudioEngine {
    return { ...baseEngine(), ...overrides };
}

function baseEngine(): AudioEngine {
    return {
        status: "ready" as const,
        positionMs: 0,
        durationMs: 42_000,
        play: jest.fn(),
        pause: jest.fn(),
        toggle: jest.fn(),
        retry: jest.fn(),
        seek: jest.fn(),
    };
}

function attachment(
    overrides: Partial<ConversationAttachment> = {},
): ConversationAttachment {
    return {
        id: "att_1",
        name: "voice.ogg",
        mime: "audio/ogg",
        sizeBytes: 2048,
        url: null,
        kind: "audio",
        mediaState: "ready",
        voice: true,
        durationMs: 42_000,
        transcriptionStatus: "none",
        ...overrides,
    };
}

function element(
    value: ConversationAttachment = attachment(),
    innerWidth?: number | null,
) {
    return (
        <I18nProvider>
            <AudioAttachment
                orgId="org_1"
                conversationId="conv_1"
                attachment={value}
                innerWidth={innerWidth}
            />
        </I18nProvider>
    );
}

async function renderPlayer(
    value: ConversationAttachment = attachment(),
    options: { mode?: "dark" | "light"; innerWidth?: number | null } = {},
) {
    return renderWithTheme(
        element(value, options.innerWidth),
        options.mode ?? "dark",
    );
}

const originalWindow = { ...Dimensions.get("window") };
const originalScreen = { ...Dimensions.get("screen") };

function setWindow(width: number, height: number, fontScale = 1): void {
    Dimensions.set({
        window: { ...originalWindow, width, height, scale: 2, fontScale },
        screen: { ...originalScreen, width, height, scale: 2, fontScale },
    });
}

beforeEach(() => {
    setLocale("en-US");
    setWindow(390, 844);
    mockUseAudioEngine.mockReset();
    mockUseAudioEngine.mockReturnValue(engine());
    mockDownload.mockReset();
    configurePlatform({ download: mockDownload });
});

afterEach(() => {
    setWindow(originalWindow.width, originalWindow.height);
    configurePlatform({ download: () => undefined });
});

describe("AudioAttachment player", () => {
    it("renders the 56 dp borderless player with a 44 dp amber button and a 4 dp progress bar", async () => {
        await renderPlayer();
        const card = screen.getByTestId("attachment-audio-att_1");
        const cardStyle = flattenedStyle(card.props.style);
        expect(cardStyle).toMatchObject({
            height: AUDIO_PLAYER_HEIGHT,
            maxWidth: AUDIO_PLAYER_MAX_WIDTH,
            backgroundColor: controlBackground("card", "dark", "rest"),
        });
        expect(positiveBorderWidths(card.props.style)).toEqual([]);
        expect(flattenedStyle(screen.getByTestId("attachment-audio-section-att_1").props.style).width).toBeLessThanOrEqual(
            AUDIO_PLAYER_MAX_WIDTH,
        );

        const toggle = screen.getByTestId("audio-toggle-att_1");
        const toggleStyle = flattenedStyle(toggle.props.style);
        expect(toggleStyle).toMatchObject({
            width: AUDIO_PLAY_BUTTON_SIZE,
            height: AUDIO_PLAY_BUTTON_SIZE,
            backgroundColor: darkTokens.popAccent,
        });
        expect(positiveBorderWidths(toggle.props.style)).toEqual([]);
        expect(toggle.props.accessibilityLabel).toBe("Play");

        const progress = screen.getByTestId("audio-progress-att_1");
        expect(flattenedStyle(progress.props.style).height).toBe(40);
        expect(progress.props.hitSlop).toMatchObject({ top: 2, bottom: 2 });
        expect(flattenedStyle(progress.props.style).height + progress.props.hitSlop.top + progress.props.hitSlop.bottom).toBe(44);
        expect(positiveBorderWidths(progress.props.style)).toEqual([]);
        const track = screen.getByTestId("audio-progress-track-att_1");
        expect(flattenedStyle(track.props.style).height).toBe(AUDIO_PROGRESS_HEIGHT);
        const fill = screen.getByTestId("audio-progress-fill-att_1");
        expect(flattenedStyle(fill.props.style)).toMatchObject({
            height: AUDIO_PROGRESS_HEIGHT,
            width: "0%",
            backgroundColor: darkTokens.popAccent,
        });
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe("Ready");
        expect(screen.getByTestId("audio-time-att_1").props.children).toBe("0:00 of 0:42");
        expect(screen.getByTestId("audio-icon-voice-att_1")).toBeTruthy();
        expect(screen.queryByTestId("audio-icon-audio-att_1")).toBeNull();
        expect(card.props.accessibilityLabel).toBe("Voice message, Ready");
    });

    it("uses a different icon and label for a common audio and shows forwarded context", async () => {
        await renderPlayer(attachment({ id: "att_common", voice: false, forwarded: true }));
        expect(screen.getByTestId("audio-icon-audio-att_common")).toBeTruthy();
        expect(screen.queryByTestId("audio-icon-voice-att_common")).toBeNull();
        expect(screen.getByTestId("attachment-audio-att_common").props.accessibilityLabel).toBe(
            "Audio · Forwarded, Ready",
        );
    });

    it("shows playing state with the pause control and plays the elapsed amber segment", async () => {
        mockUseAudioEngine.mockReturnValue(
            engine({ status: "playing", positionMs: 12_000, durationMs: 42_000 }),
        );
        await renderPlayer();
        const toggle = screen.getByTestId("audio-toggle-att_1");
        expect(toggle.props.accessibilityLabel).toBe("Pause");
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe("Playing");
        expect(screen.getByTestId("audio-time-att_1").props.children).toBe("0:12 of 0:42");
        expect(flattenedStyle(screen.getByTestId("audio-progress-fill-att_1").props.style).width).toBe("29%");
        expect(flattenedStyle(toggle.props.style).backgroundColor).toBe(darkTokens.popAccent);
    });

    it("shows paused, loading and downloading states", async () => {
        mockUseAudioEngine.mockReturnValue(engine({ status: "paused", positionMs: 5_000 }));
        const paused = await renderPlayer();
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe("Paused");
        expect(screen.getByTestId("audio-toggle-att_1").props.accessibilityLabel).toBe("Play");
        expect(screen.getByTestId("audio-time-att_1").props.children).toBe("0:05 of 0:42");
        await paused.unmount();

        mockUseAudioEngine.mockReturnValue(engine({ status: "loading" }));
        const loading = await renderPlayer();
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe("Loading");
        expect(screen.getByTestId("audio-toggle-att_1").props.accessibilityState).toMatchObject({
            busy: true,
        });
        await loading.unmount();

        mockUseAudioEngine.mockReturnValue(engine({ status: "downloading" }));
        await renderPlayer();
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe("Downloading");
        expect(screen.getByTestId("audio-toggle-att_1").props.accessibilityState).toMatchObject({
            busy: true,
        });
    });

    it("toggles playback, seeks from progress taps and accessibility actions", async () => {
        const current = engine();
        mockUseAudioEngine.mockReturnValue(current);
        await renderPlayer();
        await fireEvent.press(screen.getByTestId("audio-toggle-att_1"));
        expect(current.toggle).toHaveBeenCalledTimes(1);
        const progress = screen.getByTestId("audio-progress-att_1");
        await fireEvent(progress, "layout", {
            nativeEvent: { layout: { width: 200, height: 40, x: 0, y: 0 } },
        });
        await fireEvent.press(progress, {
            nativeEvent: { locationX: 50 },
        });
        expect(current.seek).toHaveBeenCalledWith(10_500);
        (current.seek as jest.Mock).mockClear();
        await fireEvent(progress, "accessibilityAction", {
            nativeEvent: { actionName: "increment" },
        });
        expect(current.seek).toHaveBeenCalledWith(4_200);
        await fireEvent(progress, "accessibilityAction", {
            nativeEvent: { actionName: "decrement" },
        });
        expect(current.seek).toHaveBeenLastCalledWith(0);
    });

    it("shows error with Try again and retries", async () => {
        const current = engine({ status: "error" });
        mockUseAudioEngine.mockReturnValue(current);
        await renderPlayer();
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe(
            "Could not load the audio",
        );
        expect(screen.getByTestId("attachment-audio-att_1").props.accessibilityLabel).toBe(
            "Voice message, Could not load the audio",
        );
        const retry = screen.getByTestId("audio-retry-att_1");
        expect(retry.props.accessibilityLabel).toBe("Try again");
        expect(positiveBorderWidths(retry.props.style)).toEqual([]);
        expect(outlineWidth(retry.props.style)).toBe(0);
        await fireEvent.press(retry);
        expect(current.retry).toHaveBeenCalledTimes(1);
    });

    it("shows unsupported format with Download through the platform seam", async () => {
        mockUseAudioEngine.mockReturnValue(engine({ status: "unsupported" }));
        await renderPlayer(attachment({ name: "voice.amr" }));
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe(
            "Unsupported format",
        );
        const download = screen.getByTestId("audio-download-att_1");
        expect(download.props.accessibilityLabel).toBe("Download");
        await fireEvent.press(download);
        expect(mockDownload).toHaveBeenCalledWith(
            "/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_1",
            "voice.amr",
        );
    });

    it("renders transcript states with the label and selectable text", async () => {
        const pending = await renderPlayer(attachment({ transcriptionStatus: "pending" }));
        expect(screen.getByTestId("audio-transcript-status-att_1").props.children).toBe(
            "Transcribing…",
        );
        await pending.unmount();

        mockUseAudioEngine.mockReturnValue(engine());
        const ready = await renderPlayer(
            attachment({
                transcriptionStatus: "ok",
                transcriptionText: "Hi, I wanted to know if you deliver tomorrow.",
            }),
        );
        expect(screen.getByTestId("audio-transcript-label-att_1").props.children).toBe(
            "Transcription",
        );
        const text = screen.getByTestId("audio-transcript-text-att_1");
        expect(text.props.children).toBe("Hi, I wanted to know if you deliver tomorrow.");
        expect(text.props.selectable).toBe(true);
        expect(text.props.numberOfLines).toBeUndefined();
        await ready.unmount();

        for (const [status, label] of [
            ["failed", "Transcription unavailable"],
            ["too_long", "Audio longer than 2 minutes: no transcription"],
            ["empty", "No speech identified"],
            ["none", "No transcription"],
        ] as const) {
            const view = await renderPlayer(attachment({ transcriptionStatus: status }));
            expect(screen.getByTestId("audio-transcript-status-att_1").props.children).toBe(label);
            await view.unmount();
        }
    });

    it("collapses transcripts longer than six lines with Show more and Show less", async () => {
        const longText = Array.from({ length: 8 }, (_, index) => `Line ${index + 1}`).join("\n");
        expect(transcriptVisualLineCount(longText, 260)).toBeGreaterThan(
            TRANSCRIPT_COLLAPSE_LINES,
        );
        await renderPlayer(
            attachment({ transcriptionStatus: "ok", transcriptionText: longText }),
        );
        const text = screen.getByTestId("audio-transcript-text-att_1");
        expect(text.props.numberOfLines).toBe(TRANSCRIPT_COLLAPSE_LINES);
        const toggle = screen.getByTestId("audio-transcript-toggle-att_1");
        expect(toggle.props.accessibilityLabel).toBe("Show more");
        expect(positiveBorderWidths(toggle.props.style)).toEqual([]);
        await fireEvent.press(toggle);
        expect(screen.getByTestId("audio-transcript-text-att_1").props.numberOfLines).toBeUndefined();
        expect(screen.getByTestId("audio-transcript-toggle-att_1").props.accessibilityLabel).toBe(
            "Show less",
        );
        await fireEvent.press(screen.getByTestId("audio-transcript-toggle-att_1"));
        expect(screen.getByTestId("audio-transcript-text-att_1").props.numberOfLines).toBe(
            TRANSCRIPT_COLLAPSE_LINES,
        );
    });

    it("renders pt-BR labels and the light theme without borders", async () => {
        setLocale("pt-BR");
        mockUseAudioEngine.mockReturnValue(
            engine({ status: "playing", positionMs: 3_000, durationMs: 42_000 }),
        );
        await renderPlayer(
            attachment({
                transcriptionStatus: "ok",
                transcriptionText: "Hi, I want to book.",
            }),
            { mode: "light" },
        );
        expect(screen.getByTestId("audio-state-att_1").props.children).toBe(
            audioPlayerStateLabel("playing", "pt-BR"),
        );
        expect(screen.getByTestId("audio-time-att_1").props.children).toBe(
            audioPlayerPositionLabel(3_000, 42_000, "pt-BR"),
        );
        expect(screen.getByTestId("audio-transcript-label-att_1").props.children).toBe(
            transcriptStateLabel("ok", "pt-BR"),
        );
        expect(
            flattenedStyle(screen.getByTestId("attachment-audio-att_1").props.style).backgroundColor,
        ).toBe(controlBackground("card", "light", "rest"));
        expect(flattenedStyle(screen.getByTestId("audio-toggle-att_1").props.style).backgroundColor).toBe(
            lightTokens.popAccent,
        );
        for (const id of [
            "attachment-audio-att_1",
            "audio-toggle-att_1",
            "audio-progress-att_1",
        ]) {
            expect(positiveBorderWidths(screen.getByTestId(id).props.style)).toEqual([]);
        }
    });

    it("fits a 320 dp screen with enlarged fonts and caps the card at the bubble width", async () => {
        setWindow(320, 640, 1.6);
        await renderPlayer(attachment({ id: "att_narrow" }), { innerWidth: 218 });
        const card = screen.getByTestId("attachment-audio-att_narrow");
        expect(flattenedStyle(card.props.style)).toMatchObject({
            width: 218,
            height: AUDIO_PLAYER_HEIGHT,
            maxWidth: AUDIO_PLAYER_MAX_WIDTH,
        });
        expect(flattenedStyle(card.props.style).width).toBeLessThanOrEqual(320);
        expect(
            flattenedStyle(screen.getByTestId("audio-toggle-att_narrow").props.style),
        ).toMatchObject({
            width: AUDIO_PLAY_BUTTON_SIZE,
            height: AUDIO_PLAY_BUTTON_SIZE,
        });
        expect(screen.getByTestId("audio-progress-att_narrow")).toBeTruthy();
        expect(screen.getByTestId("audio-transcript-status-att_narrow")).toBeTruthy();
    });

    it("requests the engine with the attachment identifiers and duration", async () => {
        await renderPlayer(attachment({ id: "att_engine", durationMs: 61_000 }));
        expect(mockUseAudioEngine).toHaveBeenCalledWith({
            orgId: "org_1",
            conversationId: "conv_1",
            attachmentId: "att_engine",
            name: "voice.ogg",
            mime: "audio/ogg",
            durationMs: 61_000,
        });
    });
});
