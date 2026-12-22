import "./testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, screen } from "@testing-library/react-native";
import { Platform, StyleSheet } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { spacing } from "../theme";
import { AppText } from "./AppText";
import { Button } from "./Button";
import { Sheet, type SheetProps } from "./Sheet";
import { TextField } from "./TextField";
import { installKeyboardMock } from "./testMocks";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

const originalOS = Platform.OS;

function setPlatform(os: string): void {
    Object.defineProperty(Platform, "OS", { value: os, configurable: true });
}

function withInsets(ui: ReactElement, insets: EdgeInsets) {
    return renderWithTheme(
        <SafeAreaInsetsContext.Provider value={insets}>{ui}</SafeAreaInsetsContext.Provider>,
    );
}

type RenderedNode = {
    type?: string;
    children?: RenderedNode[] | null;
};

function treeHasType(node: RenderedNode | RenderedNode[] | null, type: string): boolean {
    if (node === null) return false;
    if (Array.isArray(node)) return node.some((child) => treeHasType(child, type));
    if (node.type === type) return true;
    return treeHasType(node.children ?? null, type);
}

function sheetProps(overrides: Partial<SheetProps> = {}): SheetProps {
    return {
        visible: true,
        onClose: jest.fn(),
        title: "Filters",
        testID: "sheet",
        children: <AppText>Body</AppText>,
        ...overrides,
    };
}

describe("Sheet", () => {
    it("renders nothing while closed", async () => {
        await renderWithTheme(
            <Sheet visible={false} onClose={jest.fn()} title="Filters" testID="sheet">
                <AppText>Body</AppText>
            </Sheet>,
        );
        expect(screen.queryByTestId("sheet")).toBeNull();
        expect(screen.queryByText("Filters")).toBeNull();
    });

    it("renders a dialog with title, description, content and footer", async () => {
        await renderWithTheme(
            <Sheet
                visible
                onClose={jest.fn()}
                title="Filters"
                description="Narrow the conversation list"
                testID="sheet"
                footer={<Button variant="primary">Apply</Button>}
            >
                <AppText>Body</AppText>
            </Sheet>,
        );
        const dialog = screen.getByTestId("sheet");
        expect(dialog.props.role).toBe("dialog");
        expect(dialog.props["aria-modal"]).toBe(true);
        expect(dialog.props.accessibilityViewIsModal).toBe(true);
        expect(screen.getByText("Filters")).toBeTruthy();
        expect(screen.getByText("Narrow the conversation list")).toBeTruthy();
        expect(screen.getByText("Body")).toBeTruthy();
        expect(screen.getByText("Apply")).toBeTruthy();
    });

    it("renders its surface and controls without borders on the card plane", async () => {
        await renderWithTheme(
            <Sheet
                visible
                onClose={jest.fn()}
                title="Filters"
                testID="sheet"
                footer={<Button testID="apply" variant="subtle">Apply</Button>}
            >
                <TextField testID="query" label="Query" value="" onChangeText={jest.fn()} />
            </Sheet>,
        );
        const dialog = screen.getByTestId("sheet");
        expect(positiveBorderWidths(dialog.props.style)).toEqual([]);
        expect(outlineWidth(dialog.props.style)).toBe(0);
        const field = screen.getByTestId("query-box");
        expect(flattenedStyle(field.props.style).backgroundColor).toBe("#2a2f34");
        expect(positiveBorderWidths(field.props.style)).toEqual([]);
        const apply = screen.getByTestId("apply");
        expect(flattenedStyle(apply.props.style).backgroundColor).toBe("#2a2f34");
        expect(positiveBorderWidths(apply.props.style)).toEqual([]);
    });

    it("closes from the close button with its accessible label", async () => {
        const onClose = jest.fn();
        await renderWithTheme(
            <Sheet
                visible
                onClose={onClose}
                title="Filters"
                closeLabel="Close filters"
                testID="sheet"
            />,
        );
        const close = screen.getByTestId("sheet-close");
        expect(close.props.accessibilityLabel).toBe("Close filters");
        await fireEvent.press(close);
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("closes from the backdrop press", async () => {
        const onClose = jest.fn();
        await renderWithTheme(
            <Sheet visible onClose={onClose} title="Filters" testID="sheet" />,
            "light",
        );
        await fireEvent.press(screen.getByTestId("sheet-backdrop", { includeHiddenElements: true }));
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it.each([
        ["gestures", { top: 44, right: 0, bottom: 24, left: 0 }],
        ["three-button navigation", { top: 24, right: 0, bottom: 48, left: 0 }],
        ["side cutout", { top: 24, right: 0, bottom: 16, left: 36 }],
        ["zero", { top: 0, right: 0, bottom: 0, left: 0 }],
    ])("measures its own window and applies the insets for %s", async (_name, insets) => {
        setPlatform("ios");
        try {
            await withInsets(<Sheet {...sheetProps()} />, insets);
            const dialog = StyleSheet.flatten(screen.getByTestId("sheet").props.style);
            expect(dialog.paddingLeft).toBe(spacing.xl + insets.left);
            expect(dialog.paddingRight).toBe(spacing.xl + insets.right);
            expect(dialog.paddingBottom).toBe(spacing.xxl + insets.bottom);
            expect(dialog.maxHeight).toBe("100%");
            const frame = StyleSheet.flatten(screen.getByTestId("sheet-frame").props.style);
            expect(frame.paddingTop).toBe(insets.top);
            expect(treeHasType(screen.toJSON() as RenderedNode | RenderedNode[] | null, "RNCSafeAreaProvider")).toBe(true);
            expect(screen.getByTestId("sheet-kav")).toBeTruthy();
        } finally {
            setPlatform(originalOS);
        }
    });

    it("does not add a safe-area provider or insets on web", async () => {
        setPlatform("web");
        try {
            await withInsets(
                <Sheet {...sheetProps()} />,
                { top: 44, right: 10, bottom: 24, left: 12 },
            );
            const dialog = StyleSheet.flatten(screen.getByTestId("sheet").props.style);
            expect(dialog.paddingLeft).toBe(spacing.xl);
            expect(dialog.paddingRight).toBe(spacing.xl);
            expect(dialog.paddingBottom).toBe(spacing.xxl);
            expect(dialog.maxHeight).toBe("88%");
            const frame = StyleSheet.flatten(screen.getByTestId("sheet-frame").props.style);
            expect(frame.paddingTop).toBe(0);
            expect(treeHasType(screen.toJSON() as RenderedNode | RenderedNode[] | null, "RNCSafeAreaProvider")).toBe(false);
        } finally {
            setPlatform(originalOS);
        }
    });

    it("drops the bottom inset while a covering keyboard is open", async () => {
        setPlatform("ios");
        const keyboard = installKeyboardMock();
        try {
            const insets = { top: 44, right: 0, bottom: 34, left: 0 };
            await withInsets(<Sheet {...sheetProps()} />, insets);
            const readBottom = () =>
                StyleSheet.flatten(screen.getByTestId("sheet").props.style).paddingBottom;
            expect(readBottom()).toBe(spacing.xxl + insets.bottom);
            await act(async () => keyboard.emit("keyboardWillShow", 300));
            expect(readBottom()).toBe(spacing.xxl);
            await act(async () => keyboard.emit("keyboardWillShow", 240));
            expect(readBottom()).toBe(spacing.xxl);
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            expect(readBottom()).toBe(spacing.xxl + insets.bottom);
            await act(async () => keyboard.emit("keyboardWillHide", 0));
            expect(readBottom()).toBe(spacing.xxl + insets.bottom);
        } finally {
            keyboard.restore();
            setPlatform(originalOS);
        }
    });
});
