import {
    createContext,
    useCallback,
    useContext,
    useMemo,
    useState,
    type ReactNode,
} from "react";

export type FocusMode = {
    readonly active: boolean;
    claim(): () => void;
};

const FocusModeContext = createContext<FocusMode | null>(null);

function unclaimed(): () => void {
    return () => undefined;
}

export function FocusModeProvider({ children }: { children: ReactNode }) {
    const [claims, setClaims] = useState(0);
    const claim = useCallback(() => {
        setClaims((current) => current + 1);
        let released = false;
        return () => {
            if (released) return;
            released = true;
            setClaims((current) => (current > 0 ? current - 1 : 0));
        };
    }, []);
    const value = useMemo<FocusMode>(() => ({ active: claims > 0, claim }), [claim, claims]);
    return <FocusModeContext.Provider value={value}>{children}</FocusModeContext.Provider>;
}

export function useFocusModeOptional(): FocusMode | null {
    return useContext(FocusModeContext);
}

export function useFocusModeClaim(): () => () => void {
    const focus = useContext(FocusModeContext);
    return focus === null ? unclaimed : focus.claim;
}
