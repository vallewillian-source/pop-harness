import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { Platform, Text, TouchableOpacity } from "react-native";
import { storage } from "../platform/storage";
import { THEME_STORAGE_KEY, ThemeProvider, useTheme } from "./ThemeProvider";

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

jest.mock("../platform/storage", () => {
    const store = new Map<string, string>();
    const makeStorage = () => ({
        __store: store,
        getItem: jest.fn((key: string) => store.get(key) ?? null),
        setItem: jest.fn((key: string, value: string) => {
            store.set(key, value);
        }),
        removeItem: jest.fn((key: string) => {
            store.delete(key);
        }),
    });
    return {
        storage: makeStorage(),
    };
});

function storedValues(): Map<string, string> {
    return (storage as unknown as { __store: Map<string, string> }).__store;
}

function Probe() {
    const { mode, tokens, setTheme, toggleTheme } = useTheme();
    return (
        <>
            <Text testID="mode">{mode}</Text>
            <Text testID="bg">{tokens.pophBg}</Text>
            <Text testID="panel">{tokens.popSurfacePanel}</Text>
            <TouchableOpacity testID="to-light" onPress={() => setTheme("light")}>
                <Text>light</Text>
            </TouchableOpacity>
            <TouchableOpacity testID="to-toggle" onPress={toggleTheme}>
                <Text>toggle</Text>
            </TouchableOpacity>
        </>
    );
}

describe("ThemeProvider", () => {
    beforeEach(() => {
        jest.clearAllMocks();
        storedValues().clear();
    });

    it("defaults to dark tokens", async () => {
        await render(
            <ThemeProvider>
                <Probe />
            </ThemeProvider>,
        );
        expect(screen.getByTestId("mode").props.children).toBe("dark");
        expect(screen.getByTestId("bg").props.children).toBe("#151719");
        expect(screen.getByTestId("panel").props.children).toBe("#151719");
    });

    it("switches to light tokens and persists under the console key", async () => {
        await render(
            <ThemeProvider>
                <Probe />
            </ThemeProvider>,
        );
        await fireEvent.press(screen.getByTestId("to-light"));
        expect(screen.getByTestId("mode").props.children).toBe("light");
        expect(screen.getByTestId("bg").props.children).toBe("#ced5dc");
        expect(screen.getByTestId("panel").props.children).toBe("#ced5dc");
        expect(storage.setItem).toHaveBeenCalledWith(
            THEME_STORAGE_KEY,
            "light",
        );
        expect(storedValues().get(THEME_STORAGE_KEY)).toBe("light");
        expect(THEME_STORAGE_KEY).toBe("poph-console.theme");
    });

    it("toggles back to dark", async () => {
        await render(
            <ThemeProvider>
                <Probe />
            </ThemeProvider>,
        );
        await fireEvent.press(screen.getByTestId("to-toggle"));
        expect(screen.getByTestId("mode").props.children).toBe("light");
        await fireEvent.press(screen.getByTestId("to-toggle"));
        expect(screen.getByTestId("mode").props.children).toBe("dark");
        expect(screen.getByTestId("bg").props.children).toBe("#151719");
    });

    it("restores a persisted light choice on native", async () => {
        storedValues().set(THEME_STORAGE_KEY, "light");
        await render(
            <ThemeProvider>
                <Probe />
            </ThemeProvider>,
        );
        await waitFor(() =>
            expect(screen.getByTestId("bg").props.children).toBe("#ced5dc"),
        );
    });

    it("reads the web choice synchronously before first render", async () => {
        const originalOS = Platform.OS;
        storedValues().set(THEME_STORAGE_KEY, "light");
        Object.defineProperty(Platform, "OS", { value: "web", configurable: true });
        try {
            await render(
                <ThemeProvider>
                    <Probe />
                </ThemeProvider>,
            );
            expect(screen.getByTestId("mode").props.children).toBe("light");
            expect(screen.getByTestId("bg").props.children).toBe("#ced5dc");
        } finally {
            Object.defineProperty(Platform, "OS", { value: originalOS, configurable: true });
        }
    });
});
