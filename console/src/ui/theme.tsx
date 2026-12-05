import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useState,
    type ReactNode,
} from "react";

export type ConsoleTheme = "dark" | "light";

export const THEME_STORAGE_KEY = "poph-console.theme";

type Context = {
    theme: ConsoleTheme;
    setTheme: (theme: ConsoleTheme) => void;
    toggleTheme: () => void;
};

const ThemeContext = createContext<Context | null>(null);

function readTheme(): ConsoleTheme {
    try {
        return window.localStorage.getItem(THEME_STORAGE_KEY) === "light"
            ? "light"
            : "dark";
    } catch {
        return "dark";
    }
}

function applyTheme(theme: ConsoleTheme): void {
    if (typeof document === "undefined") return;
    document.documentElement.setAttribute("data-theme", theme);
    document.documentElement.style.colorScheme = theme;
}

function persistTheme(theme: ConsoleTheme): void {
    try {
        window.localStorage.setItem(THEME_STORAGE_KEY, theme);
    } catch {
        return;
    }
}

export function ThemeProvider({ children }: { children: ReactNode }) {
    const [theme, setThemeState] = useState<ConsoleTheme>(readTheme);

    useEffect(() => {
        applyTheme(theme);
    }, [theme]);

    const setTheme = useCallback((next: ConsoleTheme) => {
        setThemeState(next);
        persistTheme(next);
        applyTheme(next);
    }, []);

    const toggleTheme = useCallback(() => {
        setThemeState((current) => {
            const next: ConsoleTheme = current === "light" ? "dark" : "light";
            persistTheme(next);
            applyTheme(next);
            return next;
        });
    }, []);

    const value = useMemo<Context>(
        () => ({ theme, setTheme, toggleTheme }),
        [theme, setTheme, toggleTheme],
    );

    return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): Context {
    const context = useContext(ThemeContext);
    if (!context) {
        throw new Error("useTheme needs ThemeProvider");
    }
    return context;
}
