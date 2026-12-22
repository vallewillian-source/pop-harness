import "./testMocks";
import { act, renderHook } from "@testing-library/react-native";
import { Platform } from "react-native";
import { installKeyboardMock, type KeyboardMock } from "./testMocks";
import { keyboardCoversBottom, isCompactKeyboardLayout, useKeyboardHeight, useKeyboardOpen } from "./useKeyboardOpen";

const originalOS = Platform.OS;

function setPlatform(os: string): void {
    Object.defineProperty(Platform, "OS", { value: os, configurable: true });
}

let keyboard: KeyboardMock;

beforeEach(() => {
    keyboard = installKeyboardMock();
});

afterEach(() => {
    keyboard.restore();
    setPlatform(originalOS);
});

describe("useKeyboardOpen", () => {
    it("reads whether a reported keyboard covers the bottom", () => {
        expect(
            keyboardCoversBottom({
                duration: 0,
                easing: "keyboard",
                endCoordinates: { screenX: 0, screenY: 500, width: 390, height: 300 },
            }),
        ).toBe(true);
        expect(
            keyboardCoversBottom({
                duration: 0,
                easing: "keyboard",
                endCoordinates: { screenX: 0, screenY: 800, width: 390, height: 0 },
            }),
        ).toBe(false);
    });

    it("opens, survives a height change, ignores a floating keyboard and closes on iOS", async () => {
        setPlatform("ios");
        const { result } = await renderHook(() => useKeyboardOpen());
        expect(result.current).toBe(false);
        expect(keyboard.listenerCount("keyboardWillShow")).toBe(1);
        expect(keyboard.listenerCount("keyboardWillHide")).toBe(1);
        await act(async () => keyboard.emit("keyboardWillShow", 300));
        expect(result.current).toBe(true);
        await act(async () => keyboard.emit("keyboardWillShow", 240));
        expect(result.current).toBe(true);
        await act(async () => keyboard.emit("keyboardWillShow", 0));
        expect(result.current).toBe(false);
        await act(async () => keyboard.emit("keyboardWillShow", 300));
        expect(result.current).toBe(true);
        await act(async () => keyboard.emit("keyboardWillHide", 0));
        expect(result.current).toBe(false);
    });

    it("opens, survives a height change, ignores a floating keyboard and closes on Android", async () => {
        setPlatform("android");
        const { result } = await renderHook(() => useKeyboardOpen());
        expect(result.current).toBe(false);
        expect(keyboard.listenerCount("keyboardDidShow")).toBe(1);
        expect(keyboard.listenerCount("keyboardDidHide")).toBe(1);
        await act(async () => keyboard.emit("keyboardDidShow", 310));
        expect(result.current).toBe(true);
        await act(async () => keyboard.emit("keyboardDidShow", 260));
        expect(result.current).toBe(true);
        await act(async () => keyboard.emit("keyboardDidShow", 0));
        expect(result.current).toBe(false);
        await act(async () => keyboard.emit("keyboardDidShow", 310));
        expect(result.current).toBe(true);
        await act(async () => keyboard.emit("keyboardDidHide", 0));
        expect(result.current).toBe(false);
    });

    it("reports the keyboard height while a covering keyboard is open", async () => {
        setPlatform("ios");
        const { result } = await renderHook(() => useKeyboardHeight());
        expect(result.current).toBe(0);
        await act(async () => keyboard.emit("keyboardWillShow", 300));
        expect(result.current).toBe(300);
        await act(async () => keyboard.emit("keyboardWillShow", 240));
        expect(result.current).toBe(240);
        await act(async () => keyboard.emit("keyboardWillShow", 0));
        expect(result.current).toBe(0);
        await act(async () => keyboard.emit("keyboardWillShow", 300));
        await act(async () => keyboard.emit("keyboardWillHide", 0));
        expect(result.current).toBe(0);
    });

    it("marks only constrained keyboard layouts as compact", () => {
        expect(isCompactKeyboardLayout(640, 275)).toBe(true);
        expect(isCompactKeyboardLayout(915, 300)).toBe(false);
        expect(isCompactKeyboardLayout(640, 0)).toBe(false);
    });

    it("does not listen for keyboard events on web", async () => {
        setPlatform("web");
        const { result } = await renderHook(() => useKeyboardOpen());
        expect(result.current).toBe(false);
        expect(keyboard.listenerCount("keyboardWillShow")).toBe(0);
        expect(keyboard.listenerCount("keyboardDidShow")).toBe(0);
        await act(async () => keyboard.emit("keyboardWillShow", 300));
        expect(result.current).toBe(false);
    });
});
