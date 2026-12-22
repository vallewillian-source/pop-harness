jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

const mockBrandValue: {
    current: { symbol?: string; lockupDark?: string; lockupLight?: string } | null;
} = { current: null };

jest.mock("../../platform/brand", () => ({
    embeddedBrand: () => mockBrandValue.current,
}));

import "../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { Dimensions, Platform, Pressable, StyleSheet, Text, View } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { I18nProvider, setLocale, translate } from "../../i18n";
import { storage } from "../../platform/storage";
import {
    fontFamilies,
    radii,
    spacing,
    THEME_STORAGE_KEY,
    ThemeProvider,
    tokensByMode,
    useTheme,
} from "../../theme";
import { PasswordField } from "../../ui";
import { installKeyboardMock } from "../../ui/testMocks";
import { AuthHead, AuthLayout, Checkbox } from "./AuthLayout";

const INSETS = {
    gestures: { top: 44, right: 0, bottom: 24, left: 0 },
    threeButton: { top: 24, right: 0, bottom: 48, left: 0 },
    sideCutout: { top: 24, right: 0, bottom: 16, left: 40 },
    zero: { top: 0, right: 0, bottom: 0, left: 0 },
};

const LOCKUP_DARK =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 50"><path d="M2 2h196" fill="#222222"/></svg>';
const LOCKUP_LIGHT =
    '<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 50"><path d="M3 3h194" fill="#333333"/></svg>';

const ORIGINAL_WINDOW = { ...Dimensions.get("window") };
const ORIGINAL_SCREEN = { ...Dimensions.get("screen") };

function setWindow(width: number, height: number, fontScale = 1): void {
    const window = { ...ORIGINAL_WINDOW, width, height, scale: 2, fontScale };
    const screenValue = { ...ORIGINAL_SCREEN, width, height, scale: 2, fontScale };
    Dimensions.set({ window, screen: screenValue });
}

function ThemeSwitcher() {
    const { setTheme } = useTheme();
    return (
        <Pressable testID="to-light" onPress={() => setTheme("light")}>
            <Text>light</Text>
        </Pressable>
    );
}

function withInsets(ui: ReactElement, insets: EdgeInsets) {
    return render(
        <ThemeProvider>
            <ThemeSwitcher />
            <I18nProvider>
                <SafeAreaInsetsContext.Provider value={insets}>{ui}</SafeAreaInsetsContext.Provider>
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setWindow(390, 844);
    storage.setItem(THEME_STORAGE_KEY, "dark");
    mockBrandValue.current = null;
    setLocale("pt-BR");
});

afterEach(() => {
    Dimensions.set({ window: ORIGINAL_WINDOW, screen: ORIGINAL_SCREEN });
    mockBrandValue.current = null;
});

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

    it("shows the embedded brand lockup at 28 dp in both themes", async () => {
        mockBrandValue.current = { lockupDark: LOCKUP_DARK, lockupLight: LOCKUP_LIGHT };
        const { toJSON } = await withInsets(
            <AuthLayout>
                <Text>Form</Text>
            </AuthLayout>,
            INSETS.zero,
        );
        const logo = screen.getByTestId("auth-logo", { hidden: true });
        const style = StyleSheet.flatten(logo.props.style);
        expect(style.height).toBe(28);
        expect(style.width).toBe(112);
        expect(JSON.stringify(toJSON())).toContain("M2 2h196");
        await fireEvent.press(screen.getByTestId("to-light"));
        expect(JSON.stringify(toJSON())).toContain("M3 3h194");
        expect(screen.getByTestId("auth-locale-pt-BR")).toBeTruthy();
    });

    it("keeps the product name fallback without embedded brand", async () => {
        await withInsets(
            <AuthLayout>
                <Text>Form</Text>
            </AuthLayout>,
            INSETS.zero,
        );
        expect(screen.getByTestId("auth-logo").props.children).toBe("POP Harness");
    });

    it("renders the language capsule as one borderless surface with 44 dp segments", async () => {
        const dark = tokensByMode.dark;
        await withInsets(
            <AuthLayout>
                <Text>Form</Text>
            </AuthLayout>,
            INSETS.zero,
        );
        const capsule = StyleSheet.flatten(screen.getByTestId("auth-preferences").props.style);
        expect(capsule.backgroundColor).toBe(dark.popSurfaceCard);
        expect(capsule.borderRadius).toBe(radii.button);
        expect(capsule.borderWidth).toBeUndefined();
        const pt = screen.getByTestId("auth-locale-pt-BR");
        const en = screen.getByTestId("auth-locale-en-US");
        const ptStyle = StyleSheet.flatten(pt.props.style);
        const enStyle = StyleSheet.flatten(en.props.style);
        expect(ptStyle.minHeight).toBe(44);
        expect(ptStyle.minWidth).toBe(44);
        expect(ptStyle.backgroundColor).toBe(dark.popSurfaceHover);
        expect(enStyle.backgroundColor).toBe("transparent");
        expect(pt.props.accessibilityState).toEqual({ selected: true });
        expect(en.props.accessibilityState).toEqual({ selected: false });
        expect(pt.props.accessibilityLabel).toBe(
            `PT — ${translate("common.languagePortuguese")}`,
        );
        expect(StyleSheet.flatten(screen.getByText("PT").props.style).color).toBe(
            dark.pophAccentInk,
        );
        expect(StyleSheet.flatten(screen.getByText("EN").props.style).color).toBe(dark.popTextMuted);

        await fireEvent.press(en);
        await waitFor(() =>
            expect(screen.getByTestId("auth-locale-en-US").props.accessibilityState).toEqual({
                selected: true,
            }),
        );
        expect(screen.getByTestId("auth-locale-pt-BR").props.accessibilityState).toEqual({
            selected: false,
        });
        expect(StyleSheet.flatten(screen.getByText("EN").props.style).color).toBe(
            dark.pophAccentInk,
        );
        expect(en.props.accessibilityLabel).toContain("EN — ");
    });

    it("uses the light capsule and active segment tokens in the light theme", async () => {
        const light = tokensByMode.light;
        await withInsets(
            <AuthLayout>
                <Text>Form</Text>
            </AuthLayout>,
            INSETS.zero,
        );
        await fireEvent.press(screen.getByTestId("to-light"));
        const capsule = StyleSheet.flatten(screen.getByTestId("auth-preferences").props.style);
        expect(capsule.backgroundColor).toBe(light.popSurfaceCard);
        const ptStyle = StyleSheet.flatten(screen.getByTestId("auth-locale-pt-BR").props.style);
        expect(ptStyle.backgroundColor).toBe(light.popSurfaceHover);
        expect(StyleSheet.flatten(screen.getByText("PT").props.style).color).toBe(
            light.pophAccentInk,
        );
    });

    it("wraps the form in a borderless card with 20 dp padding on regular widths", async () => {
        const dark = tokensByMode.dark;
        await withInsets(
            <AuthLayout>
                <PasswordField testID="field" label="Email" value="" onChangeText={() => undefined} />
            </AuthLayout>,
            INSETS.zero,
        );
        const card = StyleSheet.flatten(screen.getByTestId("auth-card").props.style);
        expect(card.backgroundColor).toBe(dark.popSurfaceCard);
        expect(card.borderRadius).toBe(radii.card);
        expect(card.padding).toBe(20);
        expect(card.borderWidth).toBeUndefined();
        const fieldBox = StyleSheet.flatten(screen.getByTestId("field-box").props.style);
        expect(fieldBox.backgroundColor).toBe(dark.popNeutralFill);
        expect(fieldBox.borderWidth).toBeUndefined();
    });

    it("uses 16 dp card padding below 360 dp", async () => {
        setWindow(320, 640);
        await withInsets(
            <AuthLayout>
                <Text>Form</Text>
            </AuthLayout>,
            INSETS.zero,
        );
        const card = StyleSheet.flatten(screen.getByTestId("auth-card").props.style);
        expect(card.padding).toBe(16);
    });

    it("centers the card on tall screens and aligns to the top on short screens", async () => {
        await withInsets(
            <AuthLayout>
                <Text>Form</Text>
            </AuthLayout>,
            INSETS.zero,
        );
        expect(StyleSheet.flatten(screen.getByTestId("auth-center").props.style).justifyContent).toBe(
            "center",
        );
        await act(async () => setWindow(360, 640));
        await waitFor(() =>
            expect(
                StyleSheet.flatten(screen.getByTestId("auth-center").props.style).justifyContent,
            ).toBe("flex-start"),
        );
    });

    it("aligns the card to the top while the keyboard is open", async () => {
        const keyboard = installKeyboardMock();
        try {
            await withInsets(
                <AuthLayout>
                    <Text>Form</Text>
                </AuthLayout>,
                INSETS.zero,
            );
            expect(
                StyleSheet.flatten(screen.getByTestId("auth-center").props.style).justifyContent,
            ).toBe("center");
            await act(async () =>
                keyboard.emit(Platform.OS === "ios" ? "keyboardWillShow" : "keyboardDidShow", 300),
            );
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("auth-center").props.style).justifyContent,
                ).toBe("flex-start"),
            );
            await act(async () =>
                keyboard.emit(Platform.OS === "ios" ? "keyboardWillHide" : "keyboardDidHide", 0),
            );
            await waitFor(() =>
                expect(
                    StyleSheet.flatten(screen.getByTestId("auth-center").props.style).justifyContent,
                ).toBe("center"),
            );
        } finally {
            keyboard.restore();
        }
    });
});

describe("AuthHead", () => {
    it("applies the auth type scale: mono 11 eyebrow, 28/34 bold title and 14/21 subtitle", async () => {
        await render(
            <ThemeProvider>
                <I18nProvider>
                    <AuthHead eyebrow="Access" title="Sign in" subtitle="Enter your account" />
                </I18nProvider>
            </ThemeProvider>,
        );
        const eyebrow = StyleSheet.flatten(screen.getByTestId("auth-head-eyebrow").props.style);
        expect(eyebrow.fontFamily).toBe(fontFamilies.monoRegular);
        expect(eyebrow.fontSize).toBe(11);
        expect(eyebrow.lineHeight).toBe(13);
        const title = screen.getByTestId("auth-head-title");
        const titleStyle = StyleSheet.flatten(title.props.style);
        expect(titleStyle.fontFamily).toBe(fontFamilies.sansBold);
        expect(titleStyle.fontSize).toBe(28);
        expect(titleStyle.lineHeight).toBe(34);
        expect(titleStyle.fontWeight).toBe("700");
        expect(title.props.numberOfLines).toBeUndefined();
        expect(title.props.accessibilityRole).toBe("header");
        const subtitle = StyleSheet.flatten(screen.getByTestId("auth-head-subtitle").props.style);
        expect(subtitle.fontSize).toBe(14);
        expect(subtitle.lineHeight).toBe(21);
    });
});

describe("Checkbox", () => {
    it("uses a filled SelectionMark without borders and keeps the checkbox state", async () => {
        const dark = tokensByMode.dark;
        const onChange = jest.fn();
        await withInsets(
            <Checkbox testID="terms" checked={false} onChange={onChange} label="Terms">
                <Text>Terms</Text>
            </Checkbox>,
            INSETS.zero,
        );
        const box = StyleSheet.flatten(screen.getByTestId("terms-box").props.style);
        expect(box.backgroundColor).toBe(dark.pophLineReader);
        expect(box.borderWidth).toBeUndefined();
        expect(screen.getByTestId("terms").props.accessibilityRole).toBe("checkbox");
        expect(screen.getByTestId("terms").props.accessibilityState).toEqual({ checked: false });
        await fireEvent.press(screen.getByTestId("terms"));
        expect(onChange).toHaveBeenCalledWith(true);
    });

    it("fills the checked mark with the accent color", async () => {
        const dark = tokensByMode.dark;
        await withInsets(
            <Checkbox testID="terms" checked onChange={jest.fn()} label="Terms">
                <Text>Terms</Text>
            </Checkbox>,
            INSETS.zero,
        );
        const box = StyleSheet.flatten(screen.getByTestId("terms-box").props.style);
        expect(box.backgroundColor).toBe(dark.popAccent);
        expect(box.borderWidth).toBeUndefined();
        expect(screen.getByTestId("terms").props.accessibilityState).toEqual({ checked: true });
    });
});
