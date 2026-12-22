jest.mock("@expo-google-fonts/ibm-plex-sans", () => ({
    IBMPlexSans_400Regular: 1,
    IBMPlexSans_600SemiBold: 2,
    IBMPlexSans_700Bold: 3,
    useFonts: () => [true, null],
}));

jest.mock("@expo-google-fonts/ibm-plex-mono", () => ({
    IBMPlexMono_400Regular: 4,
    useFonts: () => [true, null],
}));

jest.mock("expo-status-bar", () => {
    const React = require("react");
    const styles: string[] = [];
    const StatusBar = ({ style }: { style?: string }) => {
        styles.push(style ?? "");
        return React.createElement(React.Fragment);
    };
    return { StatusBar, __styles: styles };
});

jest.mock("expo-router", () => ({
    Stack: () => null,
}));

jest.mock("../../src/core/init", () => ({ initPlatform: () => undefined }));

jest.mock("../../src/core/uiConfig", () => ({
    UiConfigProvider: ({ children }: { children: unknown }) => children,
}));

jest.mock("../../src/i18n", () => ({
    I18nProvider: ({ children }: { children: unknown }) => children,
}));

jest.mock("../../src/session", () => ({
    SessionProvider: ({ children }: { children: unknown }) => children,
    RouteGuard: ({ children }: { children: unknown }) => children,
}));

jest.mock("../../src/platform/storage", () => {
    const store = new Map<string, string>();
    const storage = {
        __store: store,
        getItem: (key: string) => store.get(key) ?? null,
        setItem: (key: string, value: string) => {
            store.set(key, value);
        },
        removeItem: (key: string) => {
            store.delete(key);
        },
    };
    return { storage };
});

import { render, waitFor } from "@testing-library/react-native";
import { storage } from "../../src/platform/storage";
import { THEME_STORAGE_KEY } from "../../src/theme";
import RootLayout from "../../app/_layout";

function statusStyles(): string[] {
    return (jest.requireMock("expo-status-bar") as { __styles: string[] }).__styles;
}

function storedValues(): Map<string, string> {
    return (storage as unknown as { __store: Map<string, string> }).__store;
}

beforeEach(() => {
    statusStyles().length = 0;
    storedValues().clear();
});

describe("RootLayout status bar", () => {
    it("uses light icons in the dark theme", async () => {
        await render(<RootLayout />);
        await waitFor(() => expect(statusStyles().length).toBeGreaterThan(0));
        expect(statusStyles()[statusStyles().length - 1]).toBe("light");
    });

    it("uses dark icons in the light theme", async () => {
        storedValues().set(THEME_STORAGE_KEY, "light");
        await render(<RootLayout />);
        await waitFor(() =>
            expect(statusStyles()[statusStyles().length - 1]).toBe("dark"),
        );
    });
});
