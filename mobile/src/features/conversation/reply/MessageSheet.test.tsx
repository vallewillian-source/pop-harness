jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

jest.mock("./SwipeToReply", () => {
    const actual = jest.requireActual("./SwipeToReply") as Record<string, unknown>;
    let active = false;
    const listeners = new Set<() => void>();
    return {
        ...actual,
        hasActivePress: () => active,
        subscribeActivePress: (listener: () => void) => {
            listeners.add(listener);
            return () => {
                listeners.delete(listener);
            };
        },
        __setMockActivePress: (value: boolean) => {
            active = value;
            for (const listener of listeners) {
                listener();
            }
        },
    };
});

import "../../../ui/testMocks";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { I18nProvider, setLocale } from "../../../i18n";
import { darkTokens, lightTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { storage } from "../../../platform/storage";
import { THEME_STORAGE_KEY } from "../../../theme";
import { MessageSheet, SHEET_ITEM_HEIGHT, SHEET_RADIUS, type MessageSheetProps } from "./MessageSheet";

function renderSheet(overrides: Partial<MessageSheetProps> = {}) {
    const props: MessageSheetProps = {
        visible: true,
        canReply: true,
        canCopy: true,
        onReply: jest.fn(),
        onCopy: jest.fn(),
        onClose: jest.fn(),
        ...overrides,
    };
    return render(
        <ThemeProvider>
            <I18nProvider>
                <MessageSheet {...props} />
            </I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
    storage.removeItem(THEME_STORAGE_KEY);
});


describe("MessageSheet", () => {
    it("shows Reply and Copy text as 52 px items in the card surface", async () => {
        const onReply = jest.fn();
        const onCopy = jest.fn();
        const onClose = jest.fn();
        await renderSheet({ onReply, onCopy, onClose });
        const panel = screen.getByTestId("message-sheet-panel");
        expect(flattenedStyle(panel.props.style)).toMatchObject({
            backgroundColor: darkTokens.popSurfaceCard,
            borderTopLeftRadius: SHEET_RADIUS,
            borderTopRightRadius: SHEET_RADIUS,
        });
        expect(positiveBorderWidths(panel.props.style)).toEqual([]);
        const reply = screen.getByTestId("message-sheet-reply");
        const copy = screen.getByTestId("message-sheet-copy");
        expect(flattenedStyle(reply.props.style).height).toBe(SHEET_ITEM_HEIGHT);
        expect(SHEET_ITEM_HEIGHT).toBe(52);
        expect(flattenedStyle(copy.props.style).height).toBe(52);
        expect(reply.props.accessibilityLabel).toBe("Reply");
        expect(copy.props.accessibilityLabel).toBe("Copy text");
        expect(screen.getByText("Reply")).toBeTruthy();
        expect(screen.getByText("Copy text")).toBeTruthy();
        expect(positiveBorderWidths(reply.props.style)).toEqual([]);
        expect(positiveBorderWidths(copy.props.style)).toEqual([]);
        await fireEvent.press(reply);
        expect(onReply).toHaveBeenCalledTimes(1);
        expect(onClose).toHaveBeenCalledTimes(1);
        await fireEvent.press(copy);
        expect(onCopy).toHaveBeenCalledTimes(1);
        expect(onClose).toHaveBeenCalledTimes(2);
    });

    it("closes through the backdrop and translates in Portuguese", async () => {
        setLocale("pt-BR");
        const onClose = jest.fn();
        await renderSheet({ onClose });
        expect(screen.getByText("Responder")).toBeTruthy();
        expect(screen.getByText("Copiar texto")).toBeTruthy();
        await fireEvent(
            screen.getByTestId("message-sheet-backdrop", { includeHiddenElements: true }),
            "responderRelease",
        );
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("hides Reply when the server does not allow replies and keeps Copy text", async () => {
        await renderSheet({ canReply: false });
        expect(screen.queryByTestId("message-sheet-reply")).toBeNull();
        expect(screen.getByTestId("message-sheet-copy")).toBeTruthy();
        expect(screen.queryByText("Reply")).toBeNull();
    });

    it("hides Copy text for messages without text", async () => {
        await renderSheet({ canCopy: false });
        expect(screen.getByTestId("message-sheet-reply")).toBeTruthy();
        expect(screen.queryByTestId("message-sheet-copy")).toBeNull();
    });

    it("renders nothing when hidden or without actions", async () => {
        const hidden = await renderSheet({ visible: false });
        expect(screen.queryByTestId("message-sheet")).toBeNull();
        await hidden.unmount();
        await renderSheet({ canReply: false, canCopy: false });
        expect(screen.queryByTestId("message-sheet")).toBeNull();
    });

    it("ignores a press from before opening and accepts a new touch", async () => {
        const onReply = jest.fn();
        const onClose = jest.fn();
        const swipeModule = jest.requireMock("./SwipeToReply") as {
            __setMockActivePress: (value: boolean) => void;
        };
        swipeModule.__setMockActivePress(true);
        await renderSheet({ onReply, onClose });
        const reply = screen.getByTestId("message-sheet-reply");
        await fireEvent.press(reply);
        expect(onReply).not.toHaveBeenCalled();
        expect(onClose).not.toHaveBeenCalled();
        swipeModule.__setMockActivePress(false);
        await fireEvent.press(reply);
        expect(onReply).not.toHaveBeenCalled();
        await fireEvent(reply, "pointerDown", { nativeEvent: {} });
        await fireEvent.press(reply);
        expect(onReply).toHaveBeenCalledTimes(1);
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("uses the light card surface in the light theme", async () => {
        storage.setItem(THEME_STORAGE_KEY, "light");
        await renderSheet();
        const panel = screen.getByTestId("message-sheet-panel");
        expect(flattenedStyle(panel.props.style).backgroundColor).toBe(
            lightTokens.popSurfaceCard,
        );
    });
});
