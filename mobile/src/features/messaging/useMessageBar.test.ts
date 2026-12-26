import "../../ui/testMocks";
import { useState } from "react";
import { act, renderHook } from "@testing-library/react-native";
import { Keyboard, Platform } from "react-native";
import {
    MESSAGE_BAR_RESTING_HEIGHT,
    MESSAGE_FIELD_MAX_HEIGHT,
    MESSAGE_FIELD_RESTING_HEIGHT,
    clampSelection,
    deleteEmojiAtSelection,
    estimateTextLines,
    insertEmojiAtSelection,
    messageFieldHeight,
    shouldSubmitOnKey,
    useMessageBar,
} from "./useMessageBar";

describe("message selection helpers", () => {
    it("inserts an emoji at the start, middle, end and over a selection", () => {
        expect(insertEmojiAtSelection("hello", { start: 0, end: 0 }, "😀")).toEqual({
            value: "😀hello",
            selection: { start: 2, end: 2 },
        });
        expect(insertEmojiAtSelection("hello", { start: 2, end: 2 }, "😀")).toEqual({
            value: "he😀llo",
            selection: { start: 4, end: 4 },
        });
        expect(insertEmojiAtSelection("hello", { start: 5, end: 5 }, "😀")).toEqual({
            value: "hello😀",
            selection: { start: 7, end: 7 },
        });
        expect(insertEmojiAtSelection("hello world", { start: 6, end: 11 }, "😀")).toEqual({
            value: "hello 😀",
            selection: { start: 8, end: 8 },
        });
    });

    it("keeps a compound emoji together when inserting and deleting", () => {
        const family = "👨‍👩‍👧‍👦";
        const inserted = insertEmojiAtSelection("ab", { start: 1, end: 1 }, family);
        expect(inserted).toEqual({
            value: `a${family}b`,
            selection: { start: 1 + family.length, end: 1 + family.length },
        });
        expect(deleteEmojiAtSelection(inserted.value, inserted.selection)).toEqual({
            value: "ab",
            selection: { start: 1, end: 1 },
        });
    });

    it("deletes a whole emoji backward and replaces a selected range", () => {
        expect(deleteEmojiAtSelection("hi👍", { start: 4, end: 4 })).toEqual({
            value: "hi",
            selection: { start: 2, end: 2 },
        });
        expect(deleteEmojiAtSelection("plain", { start: 3, end: 3 })).toBeNull();
        expect(deleteEmojiAtSelection("hello world", { start: 0, end: 5 })).toEqual({
            value: " world",
            selection: { start: 0, end: 0 },
        });
    });

    it("clamps selections to the text length", () => {
        expect(clampSelection({ start: -2, end: 99 }, 3)).toEqual({ start: 0, end: 3 });
        expect(clampSelection({ start: 4, end: 1 }, 3)).toEqual({ start: 3, end: 3 });
    });
});

describe("message field height", () => {
    it("stays at 44 resting and grows up to six lines on focus", () => {
        expect(MESSAGE_FIELD_RESTING_HEIGHT).toBe(44);
        expect(MESSAGE_BAR_RESTING_HEIGHT).toBeLessThanOrEqual(56);
        expect(
            messageFieldHeight({ text: "a\nb\nc\nd\ne\nf\ng\nh", focused: false }),
        ).toBe(44);
        expect(messageFieldHeight({ text: "one line", focused: true })).toBe(44);
        expect(messageFieldHeight({ text: "one\ntwo", focused: true })).toBe(56);
        expect(messageFieldHeight({ text: "a\nb\nc\nd\ne\nf", focused: true })).toBe(
            MESSAGE_FIELD_MAX_HEIGHT,
        );
        const twenty = Array.from({ length: 20 }, (_, index) => `line ${String(index)}`).join("\n");
        expect(messageFieldHeight({ text: twenty, focused: true })).toBe(132);
        expect(estimateTextLines(twenty, 220)).toBe(20);
    });

    it("estimates wrapped lines from the measured width", () => {
        const text = "a".repeat(60);
        expect(estimateTextLines(text, 220)).toBeGreaterThan(1);
        expect(estimateTextLines("", 220)).toBe(1);
    });

    it("applies the physical keyboard enter rule", () => {
        expect(shouldSubmitOnKey({ key: "Enter", submitOnEnter: false })).toBe(false);
        expect(shouldSubmitOnKey({ key: "a", submitOnEnter: true })).toBe(false);
        expect(shouldSubmitOnKey({ key: "Enter", submitOnEnter: true })).toBe(true);
        expect(
            shouldSubmitOnKey({ key: "Enter", shiftKey: true, submitOnEnter: true }),
        ).toBe(false);
    });
});

describe("useMessageBar", () => {
    it("tracks focus, selection changes and emoji edits", async () => {
        const onChangeText = jest.fn();
        const onSelectionChange = jest.fn();
        const { result } = await renderHook(() => {
            const [value, setValue] = useState("hello");
            return useMessageBar({
                value,
                onChangeText: (next) => {
                    setValue(next);
                    onChangeText(next);
                },
                onSelectionChange,
            });
        });
        await act(async () => result.current.handleFocus());
        expect(result.current.focused).toBe(true);
        await act(async () => {
            result.current.handleSelectionChange({
                nativeEvent: { selection: { start: 2, end: 4 } },
            } as never);
        });
        expect(onSelectionChange).toHaveBeenCalledWith({ start: 2, end: 4 });
        await act(async () => result.current.insertEmoji("😀"));
        expect(onChangeText).toHaveBeenCalledWith("he😀o");
        expect(onSelectionChange).toHaveBeenLastCalledWith({ start: 4, end: 4 });
        expect(result.current.inputSelection).toEqual({ start: 4, end: 4 });
        await act(async () => result.current.deleteEmoji());
        expect(onChangeText).toHaveBeenLastCalledWith("heo");
        expect(result.current.inputSelection).toEqual({ start: 2, end: 2 });
    });

    it("reopens the keyboard when focus is requested while the field is already focused", async () => {
        jest.useFakeTimers();
        const platformOriginal = Platform.OS;
        Object.defineProperty(Platform, "OS", { configurable: true, value: "android" });
        const visible = jest.spyOn(Keyboard, "isVisible").mockReturnValue(false);
        try {
            const { result } = await renderHook(() =>
                useMessageBar({
                    value: "",
                    onChangeText: jest.fn(),
                }),
            );
            const focus = jest.fn();
            const blur = jest.fn();
            result.current.inputRef.current = { focus, blur } as never;
            await act(async () => result.current.handleFocus());
            await act(async () => result.current.focus());
            expect(result.current.focused).toBe(true);
            expect(blur).toHaveBeenCalledTimes(1);
            expect(focus).not.toHaveBeenCalled();
            await act(async () => {
                jest.advanceTimersByTime(50);
            });
            expect(focus).toHaveBeenCalledTimes(1);
        } finally {
            visible.mockRestore();
            Object.defineProperty(Platform, "OS", { configurable: true, value: platformOriginal });
            jest.useRealTimers();
        }
    });

    it("focuses directly when the field is unfocused or the keyboard is visible", async () => {
        const platformOriginal = Platform.OS;
        Object.defineProperty(Platform, "OS", { configurable: true, value: "android" });
        const visible = jest.spyOn(Keyboard, "isVisible").mockReturnValue(true);
        try {
            const { result } = await renderHook(() =>
                useMessageBar({
                    value: "",
                    onChangeText: jest.fn(),
                }),
            );
            const focus = jest.fn();
            const blur = jest.fn();
            result.current.inputRef.current = { focus, blur } as never;
            await act(async () => result.current.focus());
            expect(blur).not.toHaveBeenCalled();
            expect(focus).toHaveBeenCalledTimes(1);
            await act(async () => result.current.handleFocus());
            focus.mockClear();
            await act(async () => result.current.focus());
            expect(blur).not.toHaveBeenCalled();
            expect(focus).toHaveBeenCalledTimes(1);
        } finally {
            visible.mockRestore();
            Object.defineProperty(Platform, "OS", { configurable: true, value: platformOriginal });
        }
    });

    it("ignores the intermediate blur while a refocus is pending", async () => {
        jest.useFakeTimers();
        const platformOriginal = Platform.OS;
        Object.defineProperty(Platform, "OS", { configurable: true, value: "android" });
        const visible = jest.spyOn(Keyboard, "isVisible").mockReturnValue(false);
        try {
            const { result } = await renderHook(() =>
                useMessageBar({
                    value: "",
                    onChangeText: jest.fn(),
                }),
            );
            const focus = jest.fn();
            const blur = jest.fn();
            result.current.inputRef.current = { focus, blur } as never;
            await act(async () => result.current.handleFocus());
            await act(async () => result.current.focus());
            await act(async () => result.current.handleBlur());
            expect(result.current.focused).toBe(true);
            await act(async () => {
                jest.advanceTimersByTime(50);
            });
            expect(focus).toHaveBeenCalledTimes(1);
        } finally {
            visible.mockRestore();
            Object.defineProperty(Platform, "OS", { configurable: true, value: platformOriginal });
            jest.useRealTimers();
        }
    });

    it("dismisses the keyboard on blur and restores focus and caret", async () => {
        jest.useFakeTimers();
        try {
            const dismiss = jest.spyOn(Keyboard, "dismiss").mockImplementation(() => undefined);
            const onSelectionChange = jest.fn();
            const { result } = await renderHook(() =>
                useMessageBar({
                    value: "text",
                    onChangeText: jest.fn(),
                    onSelectionChange,
                }),
            );
            await act(async () => {
                result.current.handleSelectionChange({
                    nativeEvent: { selection: { start: 3, end: 3 } },
                } as never);
            });
            await act(async () => result.current.blur());
            expect(result.current.focused).toBe(false);
            expect(dismiss).toHaveBeenCalled();
            await act(async () => result.current.restoreFocus());
            expect(result.current.focused).toBe(true);
            expect(result.current.inputSelection).toEqual({ start: 3, end: 3 });
            expect(onSelectionChange).toHaveBeenLastCalledWith({ start: 3, end: 3 });
            dismiss.mockRestore();
        } finally {
            jest.useRealTimers();
        }
    });
});
