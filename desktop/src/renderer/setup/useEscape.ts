import { useEffect, useRef } from "react";

export function useEscape(enabled: boolean, handler: () => void): void {
    const handlerRef = useRef(handler);
    handlerRef.current = handler;
    useEffect(() => {
        if (!enabled) {
            return;
        }
        function onKeyDown(event: KeyboardEvent): void {
            if (event.key !== "Escape" || event.defaultPrevented) {
                return;
            }
            event.preventDefault();
            handlerRef.current();
        }
        document.addEventListener("keydown", onKeyDown);
        return () => {
            document.removeEventListener("keydown", onKeyDown);
        };
    }, [enabled]);
}
