jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

const mockBar = {
    current: {
        phase: "hidden" as "hidden" | "connecting" | "reconnecting" | "failed",
        showAction: false,
        reconnect: jest.fn(),
    },
};

jest.mock("./useConnectionBar", () => ({
    CONNECTION_BAR_ANIMATION_MS: 180,
    useConnectionBar: () => mockBar.current,
}));

const mockReducedMotion = { current: true };

jest.mock("../ui/useReducedMotion", () => ({
    useReducedMotion: () => mockReducedMotion.current,
}));

import "../ui/testMocks";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { AccessibilityInfo, Animated, StyleSheet } from "react-native";
import { I18nProvider, setLocale } from "../i18n";
import { darkTokens, ThemeProvider } from "../theme";
import { ConnectionBar } from "./ConnectionBar";

async function renderBar() {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <ConnectionBar />
            </I18nProvider>
        </ThemeProvider>,
    );
}

type View = Awaited<ReturnType<typeof render>>;

async function setBar(
    view: View,
    phase: typeof mockBar.current.phase,
    showAction = false,
): Promise<void> {
    mockBar.current = {
        phase,
        showAction,
        reconnect: mockBar.current.reconnect,
    };
    await view.rerender(
        <ThemeProvider>
            <I18nProvider>
                <ConnectionBar />
            </I18nProvider>
        </ThemeProvider>,
    );
}

function frameHeight(): unknown {
    return StyleSheet.flatten(
        screen.getByTestId("connection-bar-frame", { includeHiddenElements: true }).props.style,
    ).height;
}

let announceSpy: jest.SpyInstance;

beforeEach(() => {
    setLocale("en-US");
    mockReducedMotion.current = true;
    mockBar.current = { phase: "hidden", showAction: false, reconnect: jest.fn() };
    announceSpy = jest
        .spyOn(AccessibilityInfo, "announceForAccessibility")
        .mockImplementation(() => undefined);
});

afterEach(() => {
    announceSpy.mockRestore();
});

describe("ConnectionBar", () => {
    it("renders nothing while connected", async () => {
        await renderBar();
        expect(screen.queryByTestId("connection-bar")).toBeNull();
        expect(frameHeight()).toBe(0);
        expect(announceSpy).not.toHaveBeenCalled();
    });

    it("shows the connecting state with a 14 spinner and a 32 height", async () => {
        mockBar.current = { phase: "connecting", showAction: false, reconnect: jest.fn() };
        await renderBar();
        expect(screen.getByTestId("connection-bar-label").props.children).toBe("Connecting…");
        const spinner = screen.getByTestId("connection-bar-spinner");
        expect(spinner.props.color).toBe(darkTokens.pophAccentInk);
        const label = StyleSheet.flatten(screen.getByTestId("connection-bar-label").props.style);
        expect(label.color).toBe(darkTokens.popTextSecondary);
        expect(frameHeight()).toBe(32);
        expect(announceSpy).toHaveBeenCalledWith("Connecting…");
    });

    it("shows reconnecting and exposes try now as one full-bar target of 44", async () => {
        mockBar.current = { phase: "reconnecting", showAction: true, reconnect: jest.fn() };
        await renderBar();
        expect(screen.getByTestId("connection-bar-label").props.children).toBe("Reconnecting…");
        expect(screen.getByTestId("connection-bar-action").props.children).toBe("Try now");
        expect(frameHeight()).toBe(44);
        const target = screen.getByTestId("connection-bar");
        expect(target.props.accessibilityRole).toBe("button");
        await fireEvent.press(target);
        expect(mockBar.current.reconnect).toHaveBeenCalledTimes(1);
        expect(announceSpy).toHaveBeenCalledTimes(1);
        expect(announceSpy).toHaveBeenCalledWith("Reconnecting…. Try now");
    });

    it("shows the failed state immediately with the alert icon and reconnect action", async () => {
        mockBar.current = { phase: "failed", showAction: false, reconnect: jest.fn() };
        await renderBar();
        expect(screen.getByTestId("connection-bar-alert")).toBeTruthy();
        expect(screen.getByTestId("connection-bar-label").props.children).toBe("No connection");
        expect(screen.getByTestId("connection-bar-action").props.children).toBe("Reconnect");
        expect(frameHeight()).toBe(44);
        await fireEvent.press(screen.getByTestId("connection-bar"));
        expect(mockBar.current.reconnect).toHaveBeenCalledTimes(1);
    });

    it("swaps heights directly with reduced motion and animates over 180 ms otherwise", async () => {
        const timing = jest
            .spyOn(Animated, "timing")
            .mockReturnValue({ start: jest.fn(), stop: jest.fn() } as never);
        try {
            const first = await renderBar();
            await setBar(first, "connecting");
            expect(frameHeight()).toBe(32);
            expect(timing).not.toHaveBeenCalled();
            await first.unmount();

            mockReducedMotion.current = false;
            mockBar.current = { phase: "hidden", showAction: false, reconnect: jest.fn() };
            const second = await renderBar();
            await setBar(second, "connecting");
            expect(timing).toHaveBeenCalledWith(
                expect.anything(),
                expect.objectContaining({
                    toValue: 32,
                    duration: 180,
                    useNativeDriver: false,
                }),
            );
        } finally {
            timing.mockRestore();
        }
    });

    it("announces one change per state transition once", async () => {
        const view = await renderBar();
        await setBar(view, "connecting");
        expect(announceSpy).toHaveBeenCalledTimes(1);
        await setBar(view, "connecting");
        expect(announceSpy).toHaveBeenCalledTimes(1);
        await setBar(view, "reconnecting");
        expect(announceSpy).toHaveBeenCalledTimes(2);
        expect(announceSpy).toHaveBeenLastCalledWith("Reconnecting…");
        await setBar(view, "reconnecting", true);
        expect(announceSpy).toHaveBeenCalledTimes(3);
        await setBar(view, "failed");
        expect(announceSpy).toHaveBeenCalledTimes(4);
        expect(announceSpy).toHaveBeenLastCalledWith("No connection. Reconnect");
        await setBar(view, "hidden");
        await setBar(view, "connecting");
        expect(announceSpy).toHaveBeenCalledTimes(5);
    });
});
