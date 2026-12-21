import { useEffect, useState } from "react";
import { AccessibilityInfo } from "react-native";

export function useReducedMotion(): boolean {
    const [reduced, setReduced] = useState(false);
    useEffect(() => {
        let active = true;
        AccessibilityInfo.isReduceMotionEnabled()
            .then((value) => {
                if (active) setReduced(value);
            })
            .catch(() => undefined);
        const subscription = AccessibilityInfo.addEventListener(
            "reduceMotionChanged",
            (value) => setReduced(value),
        );
        return () => {
            active = false;
            if (subscription && typeof subscription.remove === "function") {
                subscription.remove();
            }
        };
    }, []);
    return reduced;
}
