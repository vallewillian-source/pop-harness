jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import { AppState } from "react-native";
import { createAudioPlayer, setAudioModeAsync, type AudioStatus } from "expo-audio";
import { act, renderHook } from "@testing-library/react-native";
import { setToken } from "@console/api/client";
import { audioSession } from "@console/media/audioSession";
import { configurePlatform } from "@console/platform";
import { useAudioEngine } from "./audioPlayer";

const createPlayerMock = createAudioPlayer as unknown as jest.Mock;
const setAudioModeMock = setAudioModeAsync as unknown as jest.Mock;

type FakePlayer = {
    play: jest.Mock;
    pause: jest.Mock;
    seekTo: jest.Mock;
    remove: jest.Mock;
    addListener: jest.Mock;
};

type FakeCreated = {
    player: FakePlayer;
    emit: (status: Partial<AudioStatus>) => void;
    removeListener: jest.Mock;
};

function statusOf(overrides: Partial<AudioStatus> = {}): AudioStatus {
    return {
        id: "player_1",
        currentTime: 0,
        playbackState: "readyToPlay",
        timeControlStatus: "paused",
        reasonForWaitingToPlay: "",
        mute: false,
        duration: 42,
        playing: false,
        loop: false,
        didJustFinish: false,
        isBuffering: false,
        isLoaded: true,
        playbackRate: 1,
        shouldCorrectPitch: true,
        isLive: false,
        currentOffsetFromLive: null,
        error: null,
        ...overrides,
    } as AudioStatus;
}

function fakePlayer(): FakeCreated {
    let listener: ((status: AudioStatus) => void) | null = null;
    const removeListener = jest.fn();
    const player: FakePlayer = {
        play: jest.fn(),
        pause: jest.fn(),
        seekTo: jest.fn(async () => undefined),
        remove: jest.fn(),
        addListener: jest.fn((_event: string, handler: (status: AudioStatus) => void) => {
            listener = handler;
            return { remove: removeListener };
        }),
    };
    return {
        player,
        removeListener,
        emit: (partial) => {
            listener?.(statusOf(partial));
        },
    };
}

function options() {
    return {
        orgId: "org_1",
        conversationId: "conv_1",
        attachmentId: "att_1",
        name: "voice.ogg",
        mime: "audio/ogg",
        durationMs: 42_000,
    };
}

const originalAddEventListener = AppState.addEventListener;
let appStateListener: ((state: string) => void) | null = null;
let appStateSubscription: { remove: jest.Mock };

beforeEach(() => {
    setToken("poph_test_token");
    audioSession.stopAll();
    createPlayerMock.mockReset();
    setAudioModeMock.mockClear();
    configurePlatform({ apiBase: "https://api.example.test" });
    appStateListener = null;
    appStateSubscription = { remove: jest.fn() };
    AppState.addEventListener = jest.fn((event, handler) => {
        if (event === "change") {
            appStateListener = handler as unknown as (state: string) => void;
        }
        return appStateSubscription;
    }) as unknown as typeof AppState.addEventListener;
});

afterEach(() => {
    audioSession.stopAll();
    setToken(null);
    configurePlatform({ apiBase: "" });
    AppState.addEventListener = originalAddEventListener;
});

describe("native audio engine", () => {
    it("streams the protected API URL with the session header and never plays in background", async () => {
        const fake = fakePlayer();
        createPlayerMock.mockReturnValue(fake.player);
        const { result, unmount } = await renderHook(() => useAudioEngine(options()));
        expect(result.current.status).toBe("ready");
        expect(result.current.durationMs).toBe(42_000);

        await act(async () => {
            result.current.play();
        });
        expect(setAudioModeMock).toHaveBeenCalledWith({
            allowsRecording: false,
            playsInSilentMode: true,
            shouldPlayInBackground: false,
            interruptionMode: "doNotMix",
        });
        expect(createPlayerMock).toHaveBeenCalledWith(
            {
                uri: "https://api.example.test/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_1",
                headers: { authorization: "Bearer poph_test_token" },
            },
            { updateInterval: 250 },
        );
        expect(fake.player.play).toHaveBeenCalledTimes(1);
        expect(result.current.status).toBe("loading");
        expect(audioSession.activeId()).toBe("org_1:conv_1:att_1");

        await act(async () => {
            fake.emit({ isLoaded: false, playing: false });
        });
        expect(result.current.status).toBe("loading");

        await act(async () => {
            fake.emit({ isLoaded: true, playing: true, duration: 42, currentTime: 0 });
        });
        expect(result.current.status).toBe("playing");
        expect(result.current.durationMs).toBe(42_000);

        await act(async () => {
            fake.emit({ playing: true, currentTime: 12.4 });
        });
        expect(result.current.positionMs).toBe(12_400);

        await act(async () => {
            result.current.pause();
        });
        expect(fake.player.pause).toHaveBeenCalledTimes(1);
        expect(result.current.status).toBe("paused");
        expect(audioSession.activeId()).toBeNull();

        await act(async () => {
            result.current.play();
        });
        expect(createPlayerMock).toHaveBeenCalledTimes(1);
        expect(fake.player.play).toHaveBeenCalledTimes(2);
        expect(result.current.status).toBe("loading");
        await act(async () => {
            fake.emit({ playing: true, currentTime: 12.4 });
        });
        expect(result.current.status).toBe("playing");
        await unmount();
    });

    it("pauses on backgrounding, on call interruptions and when another audio starts", async () => {
        const fake = fakePlayer();
        createPlayerMock.mockReturnValue(fake.player);
        const { result, unmount } = await renderHook(() => useAudioEngine(options()));
        await act(async () => {
            result.current.play();
            fake.emit({ playing: true });
        });
        expect(result.current.status).toBe("playing");
        expect(appStateListener).not.toBeNull();

        await act(async () => {
            appStateListener?.("background");
        });
        expect(fake.player.pause).toHaveBeenCalledTimes(1);
        expect(result.current.status).toBe("paused");
        expect(audioSession.activeId()).toBeNull();

        await act(async () => {
            result.current.play();
            fake.emit({ playing: true });
        });
        expect(result.current.status).toBe("playing");

        await act(async () => {
            fake.emit({ playing: false, isLoaded: true });
        });
        expect(result.current.status).toBe("paused");
        expect(audioSession.activeId()).toBeNull();

        await act(async () => {
            result.current.play();
            fake.emit({ playing: true });
        });
        await act(async () => {
            audioSession.acquire("org_1:conv_1:att_other");
        });
        expect(result.current.status).toBe("paused");
        expect(audioSession.activeId()).toBe("org_1:conv_1:att_other");
        await unmount();
        audioSession.release("org_1:conv_1:att_other");
    });

    it("releases the player and session on unmount", async () => {
        const fake = fakePlayer();
        createPlayerMock.mockReturnValue(fake.player);
        const { result, unmount } = await renderHook(() => useAudioEngine(options()));
        await act(async () => {
            result.current.play();
            fake.emit({ playing: true });
        });
        expect(audioSession.activeId()).toBe("org_1:conv_1:att_1");
        await unmount();
        expect(fake.player.pause).toHaveBeenCalled();
        expect(fake.player.remove).toHaveBeenCalledTimes(1);
        expect(fake.removeListener).toHaveBeenCalledTimes(1);
        expect(audioSession.activeId()).toBeNull();
    });

    it("maps playback errors to error and unsupported and retries with a new player", async () => {
        const first = fakePlayer();
        const second = fakePlayer();
        createPlayerMock.mockReturnValueOnce(first.player).mockReturnValueOnce(second.player);
        const { result, unmount } = await renderHook(() => useAudioEngine(options()));
        await act(async () => {
            result.current.play();
            first.emit({ isLoaded: false, error: "Source error: HTTP 401" });
        });
        expect(result.current.status).toBe("error");
        expect(audioSession.activeId()).toBeNull();

        await act(async () => {
            result.current.retry();
        });
        expect(createPlayerMock).toHaveBeenCalledTimes(2);
        await act(async () => {
            second.emit({ isLoaded: false, error: "Unsupported format" });
        });
        expect(result.current.status).toBe("unsupported");
        expect(audioSession.activeId()).toBeNull();
        await unmount();
    });

    it("refuses to start without a session token", async () => {
        setToken(null);
        const { result, unmount } = await renderHook(() => useAudioEngine(options()));
        await act(async () => {
            result.current.play();
        });
        expect(result.current.status).toBe("error");
        expect(createPlayerMock).not.toHaveBeenCalled();
        expect(setAudioModeMock).not.toHaveBeenCalled();
        await unmount();
    });

    it("seeks in seconds and resets to ready when playback finishes", async () => {
        const fake = fakePlayer();
        createPlayerMock.mockReturnValue(fake.player);
        const { result, unmount } = await renderHook(() => useAudioEngine(options()));
        await act(async () => {
            result.current.play();
            fake.emit({ playing: true });
        });
        await act(async () => {
            result.current.seek(15_000);
        });
        expect(fake.player.seekTo).toHaveBeenCalledWith(15);
        expect(result.current.positionMs).toBe(15_000);
        await act(async () => {
            fake.emit({ playing: false, didJustFinish: true, currentTime: 42 });
        });
        expect(result.current.status).toBe("ready");
        expect(result.current.positionMs).toBe(0);
        expect(audioSession.activeId()).toBeNull();
        await unmount();
    });
});
