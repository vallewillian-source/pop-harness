jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { StyleSheet, Text } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { I18nProvider } from "../../i18n";
import { spacing, ThemeProvider } from "../../theme";
import { installKeyboardMock } from "../../ui/testMocks";
import { AuthLayout } from "./AuthLayout";

const INSETS = {
    gestures: { top: 44, right: 0, bottom: 24, left: 0 },
    threeButton: { top: 24, right: 0, bottom: 48, left: 0 },
    sideCutout: { top: 24, right: 0, bottom: 16, left: 40 },
    zero: { top: 0, right: 0, bottom: 0, left: 0 },
};

function withInsets(ui: ReactElement, insets: EdgeInsets) {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <SafeAreaInsetsContext.Provider value={insets}>{ui}</SafeAreaInsetsContext.Provider>
            </I18nProvider>
        </ThemeProvider>,
    );
}

describe("AuthLayout", () => {
    it.each(Object.entries(INSETS))(
        "reserves all four edges exactly once for %s",
        async (_name, insets) => {
            await withInsets(
                <AuthLayout>
                    <Text>Form</Text>
                </AuthLayout>,
                insets,
            );
            const root = StyleSheet.flatten(screen.getByTestId("auth-layout").props.style);
            expect(root.backgroundColor).toBe("#151719");
            expect(root.paddingTop).toBeUndefined();
            expect(root.paddingLeft).toBeUndefined();
            const scroll = StyleSheet.flatten(
                screen.getByTestId("auth-scroll").props.contentContainerStyle,
            );
            expect(scroll.paddingTop).toBe(spacing.xl + insets.top);
            expect(scroll.paddingRight).toBe(spacing.xl + insets.right);
            expect(scroll.paddingBottom).toBe(spacing.xxl + insets.bottom);
            expect(scroll.paddingLeft).toBe(spacing.xl + insets.left);
            expect(screen.getByTestId("auth-kav")).toBeTruthy();
        },
    );

    it("pads the login window by the keyboard height and restores it on close", async () => {
        const keyboard = installKeyboardMock();
        try {
            await withInsets(
                <AuthLayout>
                    <Text>Form</Text>
                </AuthLayout>,
                INSETS.gestures,
            );
            const kav = screen.getByTestId("auth-kav");
            await act(async () => {
                fireEvent(kav, "layout", {
                    nativeEvent: { layout: { x: 0, y: 0, width: 390, height: 844 } },
                    persist: () => undefined,
                });
            });
            const paddingBottom = () =>
                StyleSheet.flatten(screen.getByTestId("auth-kav").props.style).paddingBottom;
            expect(paddingBottom()).toBe(0);
            await act(async () => keyboard.emit("keyboardWillShow", 300));
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("auth-kav").props.style).paddingBottom,
                ).toBe(300),
            );
            await act(async () => keyboard.emit("keyboardWillShow", 240));
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("auth-kav").props.style).paddingBottom,
                ).toBe(240),
            );
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("auth-kav").props.style).paddingBottom,
                ).toBe(0),
            );
            await act(async () => keyboard.emit("keyboardWillHide", 0));
        } finally {
            keyboard.restore();
        }
    });
});
