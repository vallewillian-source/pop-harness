import { Platform } from "react-native";
import {
    ANDROID_EMOJI_BASELINE_API,
    EMOJI_MIN_VERSIONS,
    androidMaxEmojiVersion,
    deviceAndroidApiLevel,
    emojiMinVersion,
    filterEmojisForDevice,
    isEmojiAvailableOnAndroid,
} from "./emojiAvailability";

const sample = [
    { hexcode: "1F600", label: "grinning face" },
    { hexcode: "1F972", label: "smiling face with tear" },
    { hexcode: "1FAE0", label: "melting face" },
    { hexcode: "1FAE8", label: "shaking face" },
];

describe("emoji availability by device version", () => {
    it("maps Android api levels to the emoji version the platform can draw", () => {
        expect(ANDROID_EMOJI_BASELINE_API).toBe(29);
        expect(androidMaxEmojiVersion(29)).toBe(12);
        expect(androidMaxEmojiVersion(30)).toBe(13);
        expect(androidMaxEmojiVersion(31)).toBe(13.1);
        expect(androidMaxEmojiVersion(33)).toBe(14);
        expect(androidMaxEmojiVersion(34)).toBe(15);
        expect(androidMaxEmojiVersion(35)).toBe(15.1);
        expect(androidMaxEmojiVersion(36)).toBe(16);
    });

    it("keeps only the emojis the Android version can draw", () => {
        expect(isEmojiAvailableOnAndroid("1F600", 29)).toBe(true);
        expect(isEmojiAvailableOnAndroid("1F972", 29)).toBe(false);
        expect(isEmojiAvailableOnAndroid("1F972", 30)).toBe(true);
        expect(isEmojiAvailableOnAndroid("1FAE0", 33)).toBe(true);
        expect(isEmojiAvailableOnAndroid("1FAE8", 33)).toBe(false);
        expect(
            filterEmojisForDevice(sample, 29).map((emoji) => emoji.hexcode),
        ).toEqual(["1F600"]);
        expect(
            filterEmojisForDevice(sample, 30).map((emoji) => emoji.hexcode),
        ).toEqual(["1F600", "1F972"]);
        expect(
            filterEmojisForDevice(sample, 34).map((emoji) => emoji.hexcode),
        ).toEqual(["1F600", "1F972", "1FAE0", "1FAE8"]);
        expect(filterEmojisForDevice(sample, null)).toHaveLength(4);
    });

    it("ships a minimal table generated from the package for version 13 and newer", () => {
        expect(Object.keys(EMOJI_MIN_VERSIONS).length).toBeLessThan(260);
        expect(emojiMinVersion("1F972")).toBe(13);
        expect(emojiMinVersion("1FAE0")).toBe(14);
        expect(emojiMinVersion("1F600")).toBe(0);
        for (const version of Object.values(EMOJI_MIN_VERSIONS)) {
            expect(version).toBeGreaterThan(12);
        }
    });

    it("filters by the running Android device and skips filtering elsewhere", () => {
        const originalOS = Platform.OS;
        const originalVersion = Platform.Version;
        try {
            Object.defineProperty(Platform, "OS", { value: "android", configurable: true });
            Object.defineProperty(Platform, "Version", { value: 29, configurable: true });
            expect(deviceAndroidApiLevel()).toBe(29);
            expect(filterEmojisForDevice(sample).map((emoji) => emoji.hexcode)).toEqual([
                "1F600",
            ]);
            Object.defineProperty(Platform, "Version", { value: 33, configurable: true });
            expect(deviceAndroidApiLevel()).toBe(33);
            expect(filterEmojisForDevice(sample).map((emoji) => emoji.hexcode)).toEqual([
                "1F600",
                "1F972",
                "1FAE0",
            ]);
            Object.defineProperty(Platform, "OS", { value: "web", configurable: true });
            expect(deviceAndroidApiLevel()).toBeNull();
            expect(filterEmojisForDevice(sample)).toHaveLength(4);
        } finally {
            Object.defineProperty(Platform, "OS", { value: originalOS, configurable: true });
            Object.defineProperty(Platform, "Version", {
                value: originalVersion,
                configurable: true,
            });
        }
    });
});
