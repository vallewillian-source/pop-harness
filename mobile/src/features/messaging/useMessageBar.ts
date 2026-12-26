import { useCallback, useEffect, useRef, useState, type RefObject } from "react";
import {
    Keyboard,
    Platform,
    type LayoutChangeEvent,
    type TextInputInstance,
    type TextInputSelectionChangeEvent,
} from "react-native";
import {
    insertAtCursor,
    removeEmojiBackward,
} from "@console/components/emoji/insertAtCursor";

export const MESSAGE_BAR_RESTING_HEIGHT = 56;
export const MESSAGE_FIELD_RESTING_HEIGHT = 44;
export const MESSAGE_FIELD_MAX_HEIGHT = 132;
export const MESSAGE_FIELD_RADIUS = 22;
export const MESSAGE_FIELD_LINE_HEIGHT = 19;
export const MESSAGE_FIELD_VERTICAL_PADDING = 9;
export const MESSAGE_FIELD_HORIZONTAL_PADDING = 12;
export const DEFAULT_MESSAGE_FIELD_WIDTH = 220;
const AVERAGE_GLYPH_WIDTH = 7;

export type MessageSelection = {
    start: number;
    end: number;
};

export type MessageTextEdit = {
    value: string;
    selection: MessageSelection;
};

export type UseMessageBarOptions = {
    value: string;
    onChangeText: (value: string) => void;
    selection?: MessageSelection | null;
    onSelectionChange?: (selection: MessageSelection) => void;
};

export type UseMessageBarResult = {
    focused: boolean;
    fieldHeight: number;
    inputSelection: MessageSelection | undefined;
    inputRef: RefObject<TextInputInstance | null>;
    handleLayout: (event: LayoutChangeEvent) => void;
    handleChangeText: (value: string) => void;
    handleFocus: () => void;
    handleBlur: () => void;
    handleSelectionChange: (event: TextInputSelectionChangeEvent) => void;
    currentSelection: () => MessageSelection;
    insertEmoji: (emoji: string) => void;
    deleteEmoji: () => void;
    blur: () => void;
    focus: () => void;
    restoreFocus: () => void;
};

export function clampSelection(selection: MessageSelection, length: number): MessageSelection {
    const max = Math.max(0, length);
    const start = Math.max(0, Math.min(Math.trunc(selection.start), max));
    const end = Math.max(start, Math.min(Math.trunc(selection.end), max));
    return { start, end };
}

export function estimateTextLines(text: string, width: number): number {
    if (text === "") return 1;
    const usable = Math.max(24, width - MESSAGE_FIELD_HORIZONTAL_PADDING * 2);
    const charsPerLine = Math.max(1, Math.floor(usable / AVERAGE_GLYPH_WIDTH));
    let lines = 0;
    for (const paragraph of text.split("\n")) {
        const length = Array.from(paragraph).length;
        lines += Math.max(1, Math.ceil(length / charsPerLine));
    }
    return Math.max(1, lines);
}

export function messageFieldHeight(input: {
    text: string;
    focused: boolean;
    width?: number;
}): number {
    if (!input.focused) return MESSAGE_FIELD_RESTING_HEIGHT;
    const lines = estimateTextLines(input.text, input.width ?? DEFAULT_MESSAGE_FIELD_WIDTH);
    const content = lines * MESSAGE_FIELD_LINE_HEIGHT + MESSAGE_FIELD_VERTICAL_PADDING * 2;
    return Math.max(
        MESSAGE_FIELD_RESTING_HEIGHT,
        Math.min(MESSAGE_FIELD_MAX_HEIGHT, content),
    );
}

export function insertEmojiAtSelection(
    value: string,
    selection: MessageSelection,
    emoji: string,
): MessageTextEdit {
    const clamped = clampSelection(selection, value.length);
    const edit = insertAtCursor(value, clamped.start, clamped.end, emoji);
    return {
        value: edit.value,
        selection: { start: edit.caret, end: edit.caret },
    };
}

export function deleteEmojiAtSelection(
    value: string,
    selection: MessageSelection,
): MessageTextEdit | null {
    const clamped = clampSelection(selection, value.length);
    if (clamped.start !== clamped.end) {
        const edit = insertAtCursor(value, clamped.start, clamped.end, "");
        return {
            value: edit.value,
            selection: { start: edit.caret, end: edit.caret },
        };
    }
    const edit = removeEmojiBackward(value, clamped.start);
    if (edit === null) return null;
    return {
        value: edit.value,
        selection: { start: edit.caret, end: edit.caret },
    };
}

export function shouldSubmitOnKey(input: {
    key: string;
    shiftKey?: boolean;
    submitOnEnter: boolean;
}): boolean {
    if (!input.submitOnEnter) return false;
    if (input.key !== "Enter") return false;
    return input.shiftKey !== true;
}

export function useMessageBar(options: UseMessageBarOptions): UseMessageBarResult {
    const { value, onChangeText, selection: controlledSelection, onSelectionChange } = options;
    const inputRef = useRef<TextInputInstance | null>(null);
    const valueRef = useRef(value);
    valueRef.current = value;
    const onChangeTextRef = useRef(onChangeText);
    onChangeTextRef.current = onChangeText;
    const onSelectionChangeRef = useRef(onSelectionChange);
    onSelectionChangeRef.current = onSelectionChange;
    const controlledSelectionRef = useRef(controlledSelection);
    controlledSelectionRef.current = controlledSelection;
    const selectionRef = useRef<MessageSelection>(
        clampSelection(
            controlledSelection ?? { start: value.length, end: value.length },
            value.length,
        ),
    );
    const [overrideSelection, setOverrideSelection] = useState<MessageSelection | null>(null);
    const [focused, setFocused] = useState(false);
    const [fieldWidth, setFieldWidth] = useState(DEFAULT_MESSAGE_FIELD_WIDTH);
    const focusTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const focusedRef = useRef(false);

    useEffect(() => {
        if (controlledSelection !== undefined && controlledSelection !== null) {
            selectionRef.current = clampSelection(controlledSelection, valueRef.current.length);
        }
    }, [controlledSelection]);

    useEffect(() => {
        return () => {
            if (focusTimerRef.current !== null) {
                clearTimeout(focusTimerRef.current);
                focusTimerRef.current = null;
            }
        };
    }, []);

    const currentSelection = useCallback((): MessageSelection => {
        return clampSelection(selectionRef.current, valueRef.current.length);
    }, []);

    const handleLayout = useCallback((event: LayoutChangeEvent) => {
        const next = event.nativeEvent.layout.width;
        if (next <= 0) return;
        setFieldWidth((previous) => (Math.abs(previous - next) > 0.5 ? next : previous));
    }, []);

    const handleChangeText = useCallback((next: string) => {
        valueRef.current = next;
        setOverrideSelection(null);
        onChangeTextRef.current(next);
    }, []);

    const handleFocus = useCallback(() => {
        focusedRef.current = true;
        setFocused(true);
    }, []);

    const handleBlur = useCallback(() => {
        if (focusTimerRef.current !== null) return;
        focusedRef.current = false;
        setFocused(false);
    }, []);

    const handleSelectionChange = useCallback(
        (event: TextInputSelectionChangeEvent) => {
            const raw = event.nativeEvent.selection;
            const next = clampSelection(
                { start: raw.start, end: raw.end },
                valueRef.current.length,
            );
            selectionRef.current = next;
            setOverrideSelection(null);
            onSelectionChangeRef.current?.(next);
        },
        [],
    );

    const applyEdit = useCallback((result: MessageTextEdit) => {
        valueRef.current = result.value;
        selectionRef.current = result.selection;
        setOverrideSelection(result.selection);
        onChangeTextRef.current(result.value);
        onSelectionChangeRef.current?.(result.selection);
    }, []);

    const insertEmoji = useCallback(
        (emoji: string) => {
            if (emoji === "") return;
            applyEdit(insertEmojiAtSelection(valueRef.current, currentSelection(), emoji));
        },
        [applyEdit, currentSelection],
    );

    const deleteEmoji = useCallback(() => {
        const result = deleteEmojiAtSelection(valueRef.current, currentSelection());
        if (result !== null) applyEdit(result);
    }, [applyEdit, currentSelection]);

    const runFocus = useCallback(() => {
        try {
            inputRef.current?.focus();
        } catch {
            focusedRef.current = false;
            setFocused(false);
        }
    }, []);

    const scheduleFocus = useCallback(
        (delay: number) => {
            if (focusTimerRef.current !== null) clearTimeout(focusTimerRef.current);
            focusTimerRef.current = setTimeout(() => {
                focusTimerRef.current = null;
                runFocus();
            }, delay);
        },
        [runFocus],
    );

    const blur = useCallback(() => {
        if (focusTimerRef.current !== null) {
            clearTimeout(focusTimerRef.current);
            focusTimerRef.current = null;
        }
        focusedRef.current = false;
        setFocused(false);
        try {
            inputRef.current?.blur();
        } catch {
            setFocused(false);
        }
        try {
            Keyboard.dismiss();
        } catch {
            setFocused(false);
        }
    }, []);

    const focus = useCallback(() => {
        const wasFocused = focusedRef.current;
        focusedRef.current = true;
        setFocused(true);
        const input = inputRef.current;
        if (input === null) return;
        const keyboardHidden =
            typeof Keyboard.isVisible !== "function" || !Keyboard.isVisible();
        try {
            if (wasFocused && Platform.OS !== "web" && keyboardHidden) {
                input.blur();
                scheduleFocus(50);
                return;
            }
            input.focus();
        } catch {
            focusedRef.current = false;
            setFocused(false);
        }
    }, [scheduleFocus]);

    const restoreFocus = useCallback(() => {
        const target = currentSelection();
        selectionRef.current = target;
        setOverrideSelection(target);
        focusedRef.current = true;
        setFocused(true);
        scheduleFocus(0);
        onSelectionChangeRef.current?.(target);
    }, [currentSelection, scheduleFocus]);

    const inputSelection = overrideSelection ?? controlledSelection ?? undefined;
    const fieldHeight = messageFieldHeight({ text: value, focused, width: fieldWidth });

    return {
        focused,
        fieldHeight,
        inputSelection,
        inputRef,
        handleLayout,
        handleChangeText,
        handleFocus,
        handleBlur,
        handleSelectionChange,
        currentSelection,
        insertEmoji,
        deleteEmoji,
        blur,
        focus,
        restoreFocus,
    };
}
