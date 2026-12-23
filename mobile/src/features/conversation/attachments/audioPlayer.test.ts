jest.mock("@console/hooks/useAttachmentSource", () => ({
    requestAttachmentBlob: jest.fn(),
}));

import { AppState } from "react-native";
import { act, renderHook, waitFor } from "@testing-library/react-native";
import { setToken } from "@console/api/client";
import { requestAttachmentBlob } from "@console/hooks/useAttachmentSource";
import { audioSession } from "@console/media/audioSession";

const webEngine = require("./audioPlayer.ts") as typeof import("./audioPlayer");
const requestBlobMock = requestAttachmentBlob as jest.Mock;
const createObjectURL = jest.fn(() => "blob:audio-1");
const revokeObjectURL = jest.fn();

type Listener = () => void;

class FakeAudio {
    static instances: FakeAudio[] = [];
    static canPlayTypeResult = "maybe";
    static autoEmitPlaying = true;
    static playRejectName: string | null = null;

    src = "";
    preload = "";
    currentTime = 0;
    duration = 42;
    paused = true;
    ended = false;
    error: { code?: number; message?: string } | null = null;
    listeners = new Map<string, Set<Listener>>();
    play = jest.fn(async () => {
        if (FakeAudio.playRejectName !== null) {
            throw Object.assign(new Error("cannot play"), { name: FakeAudio.playRejectName });
        }
        this.paused = false;
        if (FakeAudio.autoEmitPlaying) this.emit("playing");
    });
    pause = jest.fn(() => {
        this.paused = true;
        this.emit("pause");
    });
    canPlayType = jest.fn((_type: string) => FakeAudio.canPlayTypeResult);

    constructor() {
        FakeAudio.instances.push(this);
    }

    addEventListener(event: string, listener: Listener): void {
        const set = this.listeners.get(event) ?? new Set<Listener>();
        set.add(listener);
        this.listeners.set(event, set);
    }

    removeEventListener(event: string, listener: Listener): void {
        this.listeners.get(event)?.delete(listener);
    }

    emit(event: string): void {
        for (const listener of [...(this.listeners.get(event) ?? [])]) listener();
    }
}

function options(attachmentId = "att_1") {
    return {
        orgId: "org_1",
        conversationId: "conv_1",
        attachmentId,
        name: "voice.ogg",
        mime: "audio/ogg",
        durationMs: 42_000,
    };
}

function createdAudio(): FakeAudio[] {
    return FakeAudio.instances.filter((audio) => audio.src !== "");
}

const originalAddEventListener = AppState.addEventListener;
let appStateListener: ((state: string) => void) | null = null;
let appStateSubscription: { remove: jest.Mock };

beforeEach(() => {
    setToken("poph_test_token");
    audioSession.stopAll();
    requestBlobMock.mockReset();
    requestBlobMock.mockResolvedValue(new Blob(["audio"], { type: "audio/ogg" }));
    createObjectURL.mockReset();
    createObjectURL.mockReturnValue("blob:audio-1");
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
    FakeAudio.instances = [];
    FakeAudio.canPlayTypeResult = "maybe";
    FakeAudio.autoEmitPlaying = true;
    FakeAudio.playRejectName = null;
    (globalThis as Record<string, unknown>).Audio = FakeAudio;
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
    delete (globalThis as Record<string, unknown>).Audio;
    AppState.addEventListener = originalAddEventListener;
});

describe("web audio engine", () => {
    it("downloads the audio with the session source on play and plays the blob URL", async () => {
        const { result, unmount } = await renderHook(() => webEngine.useAudioEngine(options()));
        expect(result.current.status).toBe("ready");
        expect(result.current.durationMs).toBe(42_000);

        await act(async () => {
            result.current.play();
        });
        await waitFor(() => expect(result.current.status).toBe("playing"));
        expect(requestBlobMock).toHaveBeenCalledWith("org_1", "conv_1", "att_1");
        expect(createObjectURL).toHaveBeenCalledTimes(1);
        expect(createdAudio()).toHaveLength(1);
        const audio = createdAudio()[0]!;
        expect(audio.src).toBe("blob:audio-1");
        expect(audio.preload).toBe("auto");
        expect(audio.play).toHaveBeenCalledTimes(1);
        expect(audioSession.activeId()).toBe("org_1:conv_1:att_1");

        audio.currentTime = 12.4;
        await act(async () => {
            audio.emit("timeupdate");
        });
        expect(result.current.positionMs).toBe(12_400);
        audio.duration = 55.2;
        await act(async () => {
            audio.emit("loadedmetadata");
        });
        expect(result.current.durationMs).toBe(55_200);

        await act(async () => {
            result.current.seek(20_000);
        });
        expect(audio.currentTime).toBe(20);
        expect(result.current.positionMs).toBe(20_000);

        await act(async () => {
            result.current.pause();
        });
        expect(audio.pause).toHaveBeenCalledTimes(1);
        expect(result.current.status).toBe("paused");
        expect(audioSession.activeId()).toBeNull();

        await act(async () => {
            result.current.play();
        });
        await waitFor(() => expect(result.current.status).toBe("playing"));
        expect(requestBlobMock).toHaveBeenCalledTimes(1);
        expect(createdAudio()).toHaveLength(1);
        expect(audio.play).toHaveBeenCalledTimes(2);
        await unmount();
    });

    it("revokes the object URL and pauses on unmount", async () => {
        const { result, unmount } = await renderHook(() => webEngine.useAudioEngine(options()));
        await act(async () => {
            result.current.play();
        });
        await waitFor(() => expect(result.current.status).toBe("playing"));
        const audio = createdAudio()[0]!;
        await unmount();
        expect(audio.pause).toHaveBeenCalled();
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:audio-1");
        expect(audioSession.activeId()).toBeNull();
    });

    it("maps missing session and failed downloads to error with retry available", async () => {
        setToken(null);
        const noToken = await renderHook(() => webEngine.useAudioEngine(options()));
        await act(async () => {
            noToken.result.current.play();
        });
        expect(noToken.result.current.status).toBe("error");
        expect(requestBlobMock).not.toHaveBeenCalled();
        await noToken.unmount();

        setToken("poph_test_token");
        requestBlobMock.mockRejectedValueOnce(new Error("HTTP 401"));
        const expired = await renderHook(() => webEngine.useAudioEngine(options()));
        await act(async () => {
            expired.result.current.play();
        });
        await waitFor(() => expect(expired.result.current.status).toBe("error"));
        expect(audioSession.activeId()).toBeNull();

        requestBlobMock.mockResolvedValueOnce(new Blob(["audio"], { type: "audio/ogg" }));
        await act(async () => {
            expired.result.current.retry();
        });
        await waitFor(() => expect(expired.result.current.status).toBe("playing"));
        expect(createdAudio()).toHaveLength(1);
        await expired.unmount();
    });

    it("shows unsupported format for codecs the browser cannot play and media decode errors", async () => {
        FakeAudio.canPlayTypeResult = "";
        const precheck = await renderHook(() => webEngine.useAudioEngine(options()));
        await act(async () => {
            precheck.result.current.play();
        });
        expect(precheck.result.current.status).toBe("unsupported");
        expect(requestBlobMock).not.toHaveBeenCalled();
        expect(audioSession.activeId()).toBeNull();
        await precheck.unmount();

        FakeAudio.canPlayTypeResult = "maybe";
        FakeAudio.autoEmitPlaying = false;
        const decode = await renderHook(() => webEngine.useAudioEngine(options()));
        await act(async () => {
            decode.result.current.play();
        });
        await waitFor(() => expect(createdAudio()).toHaveLength(1));
        const audio = createdAudio()[0]!;
        audio.error = { code: 4, message: "unsupported" };
        await act(async () => {
            audio.emit("error");
        });
        expect(decode.result.current.status).toBe("unsupported");
        expect(audioSession.activeId()).toBeNull();
        await decode.unmount();
    });

    it("maps a media error code that is not a codec problem to error", async () => {
        FakeAudio.autoEmitPlaying = false;
        const failure = await renderHook(() =>
            webEngine.useAudioEngine(options("att_network")),
        );
        await act(async () => {
            failure.result.current.play();
        });
        await waitFor(() => expect(createdAudio()).toHaveLength(1));
        const failingAudio = createdAudio()[0]!;
        failingAudio.error = { code: 2, message: "network" };
        await act(async () => {
            failingAudio.emit("error");
        });
        expect(failure.result.current.status).toBe("error");
        expect(audioSession.activeId()).toBeNull();
        await failure.unmount();
    });

    it("keeps one audio playing, pauses in background and resets after ending", async () => {
        const first = await renderHook(() => webEngine.useAudioEngine(options("att_a")));
        await act(async () => {
            first.result.current.play();
        });
        await waitFor(() => expect(first.result.current.status).toBe("playing"));
        const audio = createdAudio()[0]!;

        await act(async () => {
            audioSession.acquire("org_1:conv_1:att_other");
        });
        expect(first.result.current.status).toBe("paused");
        expect(audio.pause).toHaveBeenCalled();
        audioSession.release("org_1:conv_1:att_other");

        await act(async () => {
            first.result.current.play();
        });
        await waitFor(() => expect(first.result.current.status).toBe("playing"));
        expect(appStateListener).not.toBeNull();
        await act(async () => {
            appStateListener?.("background");
        });
        expect(first.result.current.status).toBe("paused");
        expect(audioSession.activeId()).toBeNull();

        await act(async () => {
            first.result.current.play();
        });
        await waitFor(() => expect(first.result.current.status).toBe("playing"));
        audio.ended = true;
        await act(async () => {
            audio.emit("ended");
        });
        expect(first.result.current.status).toBe("ready");
        expect(first.result.current.positionMs).toBe(0);
        expect(audioSession.activeId()).toBeNull();
        await first.unmount();
    });

    it("maps a rejected play promise to error and unsupported", async () => {
        FakeAudio.playRejectName = "NotAllowedError";
        const failure = await renderHook(() =>
            webEngine.useAudioEngine(options("att_reject")),
        );
        await act(async () => {
            failure.result.current.play();
        });
        await waitFor(() => expect(failure.result.current.status).toBe("error"));
        expect(audioSession.activeId()).toBeNull();
        await failure.unmount();

        FakeAudio.playRejectName = "NotSupportedError";
        const unsupported = await renderHook(() =>
            webEngine.useAudioEngine(options("att_reject_codec")),
        );
        await act(async () => {
            unsupported.result.current.play();
        });
        await waitFor(() => expect(unsupported.result.current.status).toBe("unsupported"));
        expect(audioSession.activeId()).toBeNull();
        await unsupported.unmount();
    });
});
