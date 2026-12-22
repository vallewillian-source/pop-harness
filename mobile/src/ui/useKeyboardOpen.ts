import { useEffect, useState } from "react";
import { Keyboard, Platform, useWindowDimensions, type KeyboardEvent } from "react-native";

const COMPACT_AVAILABLE_HEIGHT = 480;

export function keyboardCoversBottom(event: KeyboardEvent): boolean {
    return event.endCoordinates.height > 0;
}

export function isCompactKeyboardLayout(windowHeight: number, keyboardHeight: number): boolean {
    return keyboardHeight > 0 && windowHeight - keyboardHeight < COMPACT_AVAILABLE_HEIGHT;
}

export function useKeyboardHeight(): number {
    const [height, setHeight] = useState(0);
    useEffect(() => {
        if (Platform.OS === "web") return;
        const onChange = (event: KeyboardEvent) => {
            setHeight(keyboardCoversBottom(event) ? event.endCoordinates.height : 0);
        };
        const onHide = () => setHeight(0);
        const subscriptions =
            Platform.OS === "ios"
                ? [
                      Keyboard.addListener("keyboardWillShow", onChange),
                      Keyboard.addListener("keyboardWillHide", onHide),
                  ]
                : [
                      Keyboard.addListener("keyboardDidShow", onChange),
                      Keyboard.addListener("keyboardDidHide", onHide),
                  ];
        return () => {
            for (const subscription of subscriptions) {
                subscription.remove();
            }
        };
    }, []);
    return height;
}

export function useKeyboardOpen(): boolean {
    return useKeyboardHeight() > 0;
}

export function useKeyboardCompact(): boolean {
    const keyboardHeight = useKeyboardHeight();
    const { height } = useWindowDimensions();
    return isCompactKeyboardLayout(height, keyboardHeight);
}
