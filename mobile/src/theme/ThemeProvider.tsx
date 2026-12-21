import AsyncStorage from "@react-native-async-storage/async-storage";
import {
    IBMPlexMono_400Regular,
    useFonts as useMonoFonts,
} from "@expo-google-fonts/ibm-plex-mono";
import {
    IBMPlexSans_400Regular,
    IBMPlexSans_600SemiBold,
    IBMPlexSans_700Bold,
    useFonts as useSansFonts,
} from "@expo-google-fonts/ibm-plex-sans";
import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useState,
    type ReactNode,
} from "react";
import { Platform } from "react-native";
import { radii, sizes, spacing } from "./spacing";
import { tokensByMode, type ThemeMode, type ThemeTokens } from "./tokens";
import { fontFamilies, typography, type Typography } from "./typography";

export const THEME_STORAGE_KEY = "poph-console.theme";

export type ThemeContextValue = {
    mode: ThemeMode;
    theme: ThemeMode;
    tokens: ThemeTokens;
    colors: ThemeTokens;
    typography: Typography;
    fontFamilies: typeof fontFamilies;
    spacing: typeof spacing;
    radii: typeof radii;
    sizes: typeof sizes;
    fontsLoaded: boolean;
    setTheme: (mode: ThemeMode) => void;
    setMode: (mode: ThemeMode) => void;
    toggleTheme: () => void;
};

const ThemeContext = createContext<ThemeContextValue | null>(null);


type WebStorage = {
    getItem: (key: string) => string | null;
    setItem: (key: string, value: string) => void;
};

function webStorage(): WebStorage | null {
    const storage = Reflect.get(globalThis, "local" + "Storage") as
        | WebStorage
        | undefined;
    return storage ?? null;
}

function isLight(value: string | null | undefined): boolean {
    return value === "light";
}

export function readStoredModeSync(): ThemeMode {
    if (Platform.OS === "web") {
        try {
            return isLight(webStorage()?.getItem(THEME_STORAGE_KEY))
                ? "light"
                : "dark";
        } catch {
            return "dark";
        }
    }
    return "dark";
}

export function applyWebTheme(mode: ThemeMode): void {
    if (Platform.OS !== "web") return;
    const root = globalThis.document?.documentElement;
    if (!root) return;
    root.setAttribute("data-theme", mode);
    root.style.colorScheme = mode;
}

export function persistMode(mode: ThemeMode): void {
    if (Platform.OS === "web") {
        try {
            webStorage()?.setItem(THEME_STORAGE_KEY, mode);
        } catch {
            return;
        }
        return;
    }
    void AsyncStorage.setItem(THEME_STORAGE_KEY, mode).catch(() => undefined);
}

export function ThemeProvider({ children }: { children: ReactNode }) {
    const [sansLoaded] = useSansFonts({
        IBMPlexSans_400Regular,
        IBMPlexSans_600SemiBold,
        IBMPlexSans_700Bold,
    });
    const [monoLoaded] = useMonoFonts({ IBMPlexMono_400Regular });

    const [mode, setModeState] = useState<ThemeMode>(() => {
        const initial = readStoredModeSync();
        applyWebTheme(initial);
        return initial;
    });

    useEffect(() => {
        if (Platform.OS === "web") return;
        let cancelled = false;
        void AsyncStorage.getItem(THEME_STORAGE_KEY)
            .then((stored) => {
                if (!cancelled && isLight(stored)) setModeState("light");
            })
            .catch(() => undefined);
        return () => {
            cancelled = true;
        };
    }, []);

    const setTheme = useCallback((next: ThemeMode) => {
        setModeState(next);
        persistMode(next);
        applyWebTheme(next);
    }, []);

    const toggleTheme = useCallback(() => {
        setModeState((current) => {
            const next: ThemeMode = current === "light" ? "dark" : "light";
            persistMode(next);
            applyWebTheme(next);
            return next;
        });
    }, []);

    const tokens = tokensByMode[mode];

    const value = useMemo<ThemeContextValue>(
        () => ({
            mode,
            theme: mode,
            tokens,
            colors: tokens,
            typography,
            fontFamilies,
            spacing,
            radii,
            sizes,
            fontsLoaded: sansLoaded && monoLoaded,
            setTheme,
            setMode: setTheme,
            toggleTheme,
        }),
        [mode, tokens, sansLoaded, monoLoaded, setTheme, toggleTheme],
    );

    return <ThemeContext.Provider value={value}>{children}</ThemeContext.Provider>;
}

export function useTheme(): ThemeContextValue {
    const context = useContext(ThemeContext);
    if (!context) {
        throw new Error("useTheme needs ThemeProvider");
    }
    return context;
}

export function useThemeMode(): ThemeMode {
    return useTheme().mode;
}
