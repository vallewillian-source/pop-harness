import { useEffect, useState } from "react";

export const LOADING_PLACEHOLDER_DELAY_MS = 300;

export function useDelayedVisible(delayMs: number = LOADING_PLACEHOLDER_DELAY_MS): boolean {
    const [visible, setVisible] = useState(delayMs <= 0);

    useEffect(() => {
        if (delayMs <= 0) {
            setVisible(true);
            return undefined;
        }
        const timer = setTimeout(() => setVisible(true), delayMs);
        return () => clearTimeout(timer);
    }, [delayMs]);

    return visible;
}
