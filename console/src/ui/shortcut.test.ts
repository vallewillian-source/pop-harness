import { afterEach, describe, expect, it } from "vitest";
import { textShortcut } from "./shortcut";

const original = navigator.platform;

function setPlatform(value: string) {
    Object.defineProperty(navigator, "platform", { configurable: true, value });
}

afterEach(() => {
    setPlatform(original);
});

describe("textShortcut", () => {
    it("shows the command key on Apple platforms", () => {
        setPlatform("MacIntel");
        expect(textShortcut()).toBe("⌘K");
    });

    it("shows the command key on iPhone and iPad", () => {
        setPlatform("iPhone");
        expect(textShortcut()).toBe("⌘K");
        setPlatform("iPad");
        expect(textShortcut()).toBe("⌘K");
    });

    it("shows Ctrl K on other platforms", () => {
        setPlatform("Win32");
        expect(textShortcut()).toBe("Ctrl K");
        setPlatform("Linux x86_64");
        expect(textShortcut()).toBe("Ctrl K");
    });
});
