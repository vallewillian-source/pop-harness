import { useEffect, useState } from "react";

export const MOBILE_BREAKPOINT = 768;
export const MOBILE_QUERY = `(max-width: ${MOBILE_BREAKPOINT}px)`;

export function matches(query: string): boolean {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
        return false;
    }
    return window.matchMedia(query).matches;
}

export function useMediaQuery(query: string): boolean {
    const [value, setValue] = useState(() => matches(query));

    useEffect(() => {
        if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
            return;
        }
        const list = window.matchMedia(query);
        const update = () => setValue(list.matches);
        update();
        list.addEventListener?.("change", update);
        return () => list.removeEventListener?.("change", update);
    }, [query]);

    return value;
}

export function useIsMobile(): boolean {
    return useMediaQuery(MOBILE_QUERY);
}
