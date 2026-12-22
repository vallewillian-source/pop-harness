jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import { act, renderHook } from "@testing-library/react-native";
import { Platform } from "react-native";
import type { KeyValueStorage } from "@console/platform";
import {
    DEFAULT_RECENTS,
    RECENTS_LIMIT,
    RECENTS_STORAGE_KEY,
    addRecent,
    parseRecentList,
    useMobileRecentEmojis,
} from "./useMobileRecentEmojis";

function memoryStorage(initial: Record<string, string> = {}) {
    const values = new Map<string, string>(Object.entries(initial));
    const storage: KeyValueStorage = {
        getItem: (key) => values.get(key) ?? null,
        setItem: (key, value) => {
            values.set(key, value);
        },
        removeItem: (key) => {
            values.delete(key);
        },
    };
    return { storage, values };
}

const originalOS = Platform.OS;

function setPlatform(os: string): void {
    Object.defineProperty(Platform, "OS", { value: os, configurable: true });
}

afterEach(() => {
    setPlatform(originalOS);
    jest.useRealTimers();
});

describe("recent emoji helpers", () => {
    it("moves a repeated emoji to the front and keeps at most 32", () => {
        expect(addRecent(["😀", "❤️"], "❤️")).toEqual(["❤️", "😀"]);
        let recents: string[] = [];
        for (let index = 0; index < 40; index += 1) {
            recents = addRecent(recents, `e${String(index)}`);
        }
        expect(recents).toHaveLength(RECENTS_LIMIT);
        expect(recents[0]).toBe("e39");
        expect(recents[31]).toBe("e8");
    });

    it("parses valid lists and rejects empty or invalid payloads", () => {
        expect(parseRecentList(null)).toBeNull();
        expect(parseRecentList("not json")).toBeNull();
        expect(parseRecentList("{}")).toBeNull();
        expect(parseRecentList("[]")).toBeNull();
        expect(parseRecentList('["🔥", 3, "", "😀"]')).toEqual(["🔥", "😀"]);
    });
});

describe("useMobileRecentEmojis", () => {
    it("starts with the default list on first use without writing it", async () => {
        setPlatform("ios");
        const setItem = jest.fn();
        const storage: KeyValueStorage = {
            getItem: () => null,
            setItem,
            removeItem: jest.fn(),
        };
        const { result } = await renderHook(() =>
            useMobileRecentEmojis({ storage }),
        );
        expect(result.current.ready).toBe(true);
        expect(result.current.recents).toEqual([...DEFAULT_RECENTS]);
        expect(setItem).not.toHaveBeenCalled();
    });

    it("persists order, deduplicates and caps the list at 32", async () => {
        setPlatform("ios");
        const { storage, values } = memoryStorage();
        const { result } = await renderHook(() =>
            useMobileRecentEmojis({ storage }),
        );
        await act(async () => {
            result.current.pushRecent("🔥");
            result.current.pushRecent("😀");
            result.current.pushRecent("🔥");
        });
        expect(result.current.recents.slice(0, 3)).toEqual(["🔥", "😀", ...DEFAULT_RECENTS.slice(0, 1)]);
        expect(JSON.parse(values.get(RECENTS_STORAGE_KEY) ?? "[]")).toEqual(
            result.current.recents,
        );
        await act(async () => {
            for (let index = 0; index < 45; index += 1) {
                result.current.pushRecent(`x${String(index)}`);
            }
        });
        expect(result.current.recents).toHaveLength(RECENTS_LIMIT);
        expect(result.current.recents[0]).toBe("x44");
        const second = await renderHook(() => useMobileRecentEmojis({ storage }));
        expect(second.result.current.recents).toEqual(result.current.recents);
    });

    it("returns the stored list instead of the defaults", async () => {
        setPlatform("android");
        const { storage } = memoryStorage({
            [RECENTS_STORAGE_KEY]: JSON.stringify(["😀", "😂"]),
        });
        const { result } = await renderHook(() =>
            useMobileRecentEmojis({ storage }),
        );
        expect(result.current.ready).toBe(true);
        expect(result.current.recents).toEqual(["😀", "😂"]);
    });

    it("waits for a late Android cache load and merges picks without losing the saved list", async () => {
        jest.useFakeTimers();
        setPlatform("android");
        let store: string | null = null;
        const writes: string[] = [];
        const storage: KeyValueStorage = {
            getItem: () => store,
            setItem: (_key, value) => {
                writes.push(value);
            },
            removeItem: jest.fn(),
        };
        const { result } = await renderHook(() =>
            useMobileRecentEmojis({
                storage,
                androidRetryDelayMs: 10,
                androidMaxAttempts: 5,
            }),
        );
        expect(result.current.ready).toBe(false);
        expect(result.current.recents).toEqual([]);
        await act(async () => {
            result.current.pushRecent("🔥");
        });
        expect(writes).toEqual([]);
        store = JSON.stringify(["😀", "❤️"]);
        await act(async () => {
            jest.advanceTimersByTime(10);
            await Promise.resolve();
        });
        expect(result.current.ready).toBe(true);
        expect(result.current.recents).toEqual(["🔥", "😀", "❤️"]);
        expect(writes).toHaveLength(1);
        expect(JSON.parse(writes[0] ?? "[]")).toEqual(["🔥", "😀", "❤️"]);
    });

    it("falls back to defaults after waiting on Android without overwriting storage", async () => {
        jest.useFakeTimers();
        setPlatform("android");
        const setItem = jest.fn();
        const storage: KeyValueStorage = {
            getItem: () => null,
            setItem,
            removeItem: jest.fn(),
        };
        const { result } = await renderHook(() =>
            useMobileRecentEmojis({
                storage,
                androidRetryDelayMs: 5,
                androidMaxAttempts: 2,
            }),
        );
        expect(result.current.ready).toBe(false);
        await act(async () => {
            jest.advanceTimersByTime(20);
            await Promise.resolve();
        });
        expect(result.current.ready).toBe(true);
        expect(result.current.recents).toEqual([...DEFAULT_RECENTS]);
        expect(setItem).not.toHaveBeenCalled();
    });
});
