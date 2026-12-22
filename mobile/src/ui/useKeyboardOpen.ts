import { useEffect, useState } from "react";
import { Keyboard, Platform, type KeyboardEvent } from "react-native";

export function keyboardCoversBottom(event: KeyboardEvent): boolean {
    return event.endCoordinates.height > 0;
}

export function useKeyboardOpen(): boolean {
    const [open, setOpen] = useState(false);
    useEffect(() => {
        if (Platform.OS === "web") return;
        const onChange = (event: KeyboardEvent) => {
            setOpen(keyboardCoversBottom(event));
        };
        const onHide = () => setOpen(false);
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
    return open;
}
