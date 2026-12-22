import { useCallback, useEffect, useRef, useState } from "react";
import { Platform, type ViewStyle } from "react-native";
import type { ThemeTokens } from "../theme";

export const FOCUS_RING_WIDTH = 2;

export type FocusModality = "keyboard" | "pointer";

type DocumentListenerTarget = {
    addEventListener?: (type: string, listener: () => void, capture?: boolean) => void;
};

let modality: FocusModality = "pointer";
let installed = false;

export function setFocusModality(next: FocusModality): void {
    modality = next;
}

export function focusModality(): FocusModality {
    return modality;
}

function installModalityListeners(): void {
    if (installed || Platform.OS !== "web") return;
    const root = globalThis as unknown as { document?: DocumentListenerTarget };
    const doc = root.document;
    if (doc === undefined || typeof doc.addEventListener !== "function") return;
    installed = true;
    doc.addEventListener("keydown", () => setFocusModality("keyboard"), true);
    const pointer = () => setFocusModality("pointer");
    doc.addEventListener("pointerdown", pointer, true);
    doc.addEventListener("mousedown", pointer, true);
    doc.addEventListener("touchstart", pointer, true);
}

installModalityListeners();

export function focusRing(keyboardFocused: boolean, tokens: ThemeTokens): ViewStyle {
    if (!keyboardFocused) {
        return { outlineWidth: 0 };
    }
    return {
        outlineWidth: FOCUS_RING_WIDTH,
        outlineStyle: "solid",
        outlineColor: tokens.pophAccentInk,
        outlineOffset: 2,
    };
}

export function useFocusRing() {
    const [focused, setFocused] = useState(false);
    const [keyboardFocused, setKeyboardFocused] = useState(false);
    const pointer = useRef(false);
    useEffect(() => {
        installModalityListeners();
    }, []);
    const onFocus = useCallback(() => {
        const keyboard = Platform.OS === "web" ? modality === "keyboard" : !pointer.current;
        pointer.current = false;
        setFocused(true);
        setKeyboardFocused(keyboard);
    }, []);
    const onBlur = useCallback(() => {
        pointer.current = false;
        setFocused(false);
        setKeyboardFocused(false);
    }, []);
    const onPointerDown = useCallback(() => {
        pointer.current = true;
        modality = "pointer";
    }, []);
    return {
        focused,
        keyboardFocused,
        focusHandlers: { onFocus, onBlur, onPointerDown },
    };
}
