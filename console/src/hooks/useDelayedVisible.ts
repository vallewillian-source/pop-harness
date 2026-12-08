import { useEffect, useState } from "react";

/** How long a loading placeholder waits before it appears. Loads that finish sooner never show it. */
export const LOADING_PLACEHOLDER_DELAY_MS = 300;

/**
 * Becomes true only after the component has been mounted for `delayMs`.
 * Used so skeletons do not flash when the data arrives almost at once.
 */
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
