import {
    createContext,
    useCallback,
    useContext,
    useMemo,
    useState,
    type ReactNode,
} from "react";

export type ConsoleMode = "essential" | "advanced";

const STORAGE_KEY = "poph-console.mode";

type Context = {
    mode: ConsoleMode;
    advanced: boolean;
    setMode: (mode: ConsoleMode) => void;
    toggleMode: () => void;
};

const ModeContext = createContext<Context | null>(null);

function readMode(): ConsoleMode {
    try {
        return window.localStorage.getItem(STORAGE_KEY) === "advanced"
            ? "advanced"
            : "essential";
    } catch {
        return "essential";
    }
}

export function ConsoleModeProvider({ children }: { children: ReactNode }) {
    const [mode, setModeState] = useState<ConsoleMode>(readMode);

    const setMode = useCallback((next: ConsoleMode) => {
        setModeState(next);
        try {
            window.localStorage.setItem(STORAGE_KEY, next);
        } catch {
            return;
        }
    }, []);

    const toggleMode = useCallback(() => {
        setModeState((current) => {
            const next: ConsoleMode = current === "advanced" ? "essential" : "advanced";
            try {
                window.localStorage.setItem(STORAGE_KEY, next);
            } catch {
                return next;
            }
            return next;
        });
    }, []);

    const value = useMemo<Context>(
        () => ({ mode, advanced: mode === "advanced", setMode, toggleMode }),
        [mode, setMode, toggleMode],
    );

    return <ModeContext.Provider value={value}>{children}</ModeContext.Provider>;
}

export function useConsoleMode(): Context {
    const context = useContext(ModeContext);
    if (!context) {
        throw new Error("useConsoleMode needs ConsoleModeProvider");
    }
    return context;
}

/** Read-only view for parts that can render outside the shell (Essential when absent). */
export function useConsoleAdvanced(): boolean {
    return useContext(ModeContext)?.advanced ?? false;
}
