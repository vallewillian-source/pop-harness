jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

jest.mock("./attachmentSource", () => ({
    ...jest.requireActual("./attachmentSource"),
    useAttachmentSource: jest.fn(),
    downloadAttachmentSource: jest.fn(),
}));

import "../../../ui/testMocks";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { Platform, StyleSheet } from "react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import { configurePlatform } from "@console/platform";
import { I18nProvider, setLocale } from "../../../i18n";
import { darkTokens, spacing, ThemeProvider } from "../../../theme";
import { positiveBorderWidths } from "../../../ui/testStyles";
import { ImageViewer } from "./ImageViewer";
import { clearImageSizeCache } from "./imageLayout";
import { downloadAttachmentSource, useAttachmentSource } from "./attachmentSource";
import type { AttachmentSourceState } from "./types";

const mockUseSource = useAttachmentSource as jest.Mock<AttachmentSourceState>;
const mockDownload = downloadAttachmentSource as jest.Mock;

const originalOS = Platform.OS;

function setPlatform(os: string): void {
    Object.defineProperty(Platform, "OS", { value: os, configurable: true });
}

function sourceState(overrides: Partial<AttachmentSourceState> = {}): AttachmentSourceState {
    return {
        status: "ready",
        url: "blob:viewer-image",
        headers: undefined,
        blob: null,
        targetRef: jest.fn(),
        retry: jest.fn(),
        ensure: jest.fn(async () => new Blob()),
        ...overrides,
    };
}

function viewerElement(overrides: Partial<Parameters<typeof ImageViewer>[0]> = {}) {
    return (
        <ThemeProvider>
            <I18nProvider>
                <ImageViewer
                    visible
                    onClose={jest.fn()}
                    orgId="org_1"
                    conversationId="conv_1"
                    attachment={{
                        id: "att_img",
                        name: "photo.png",
                        mime: "image/png",
                        sizeBytes: 2048,
                        url: null,
                    }}
                    authorName="Maria"
                    timeLabel="14:32"
                    {...overrides}
                />
            </I18nProvider>
        </ThemeProvider>
    );
}

function loadImage() {
    const image = screen.getByTestId("image-viewer-image");
    fireEvent(image, "load", { nativeEvent: { source: { width: 400, height: 300 } } });
}

beforeEach(() => {
    setPlatform(originalOS);
    setLocale("en-US");
    clearImageSizeCache();
    mockUseSource.mockReset();
    mockUseSource.mockReturnValue(sourceState());
    mockDownload.mockReset();
    mockDownload.mockResolvedValue(undefined);
    configurePlatform({
        storage: {
            getItem: () => null,
            setItem: () => undefined,
            removeItem: () => undefined,
        },
    });
});

afterEach(() => {
    setPlatform(originalOS);
});

describe("ImageViewer", () => {
    it("renders the dark full-screen viewer with controls, author, caption and close", async () => {
        setPlatform("web");
        const onClose = jest.fn();
        await render(viewerElement({ onClose }));
        expect(screen.getByTestId("image-viewer-loading")).toBeTruthy();
        expect(screen.getByTestId("image-viewer-root").props.style.backgroundColor).toBe(
            darkTokens.pophRailBg,
        );
        expect(flattened(screen.getByTestId("image-viewer").props.style).backgroundColor).toBe(
            "#101214",
        );
        expect(screen.getByTestId("image-viewer-author").props.children).toBe("Maria · 14:32");
        expect(screen.getByTestId("image-viewer-caption").props.children).toBe(
            "photo.png · 2 KB",
        );
        const close = screen.getByTestId("image-viewer-close");
        expect(close.props.accessibilityLabel).toBe("Close");
        expect(flattened(close.props.style).width).toBe(44);
        expect(flattened(close.props.style).height).toBe(44);
        expect(screen.getByTestId("image-viewer-download")).toBeTruthy();
        expect(positiveBorderWidths(screen.getByTestId("image-viewer").props.style)).toEqual([]);
        expect(positiveBorderWidths(screen.getByTestId("image-viewer-topbar").props.style)).toEqual(
            [],
        );

        await act(async () => loadImage());
        expect(screen.queryByTestId("image-viewer-loading")).toBeNull();
        const image = screen.getByTestId("image-viewer-image");
        expect(image.props.accessibilityLabel).toBe("photo.png");
        expect(image.props.source).toMatchObject({ uri: "blob:viewer-image" });
        expect(flattened(image.props.style).width).toBe(400);
        expect(flattened(image.props.style).height).toBe(300);

        await act(async () => fireEvent.press(close));
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("keeps the dark tokens when the app is in the light theme", async () => {
        setPlatform("web");
        const store = new Map<string, string>([["poph-console.theme", "light"]]);
        configurePlatform({
            storage: {
                getItem: (key) => store.get(key) ?? null,
                setItem: (key, value) => {
                    store.set(key, value);
                },
                removeItem: (key) => {
                    store.delete(key);
                },
            },
        });
        await render(viewerElement());
        expect(flattened(screen.getByTestId("image-viewer").props.style).backgroundColor).toBe(
            darkTokens.pophRailBg,
        );
        expect(flattened(screen.getByTestId("image-viewer-author").props.style).color).toBe(
            darkTokens.popTextPrimary,
        );
        expect(flattened(screen.getByTestId("image-viewer-caption").props.style).color).toBe(
            darkTokens.popTextSecondary,
        );
    });

    it("shows the spinner while loading and the error with retry when loading fails", async () => {
        setPlatform("web");
        await render(viewerElement());
        expect(screen.getByTestId("image-viewer-loading")).toBeTruthy();
        const image = screen.getByTestId("image-viewer-image");
        await act(async () => fireEvent(image, "error"));
        expect(screen.getByTestId("image-viewer-error")).toBeTruthy();
        expect(screen.getByText("Could not load the image")).toBeTruthy();
        expect(screen.getByText("Try again")).toBeTruthy();
        const retry = screen.getByTestId("image-viewer-retry");
        await act(async () => fireEvent.press(retry));
        expect(mockUseSource.mock.results[0]?.value.retry).toHaveBeenCalledTimes(1);
        expect(screen.getByTestId("image-viewer-loading")).toBeTruthy();
        expect(screen.queryByTestId("image-viewer-error")).toBeNull();
        await act(async () => loadImage());
        expect(screen.queryByTestId("image-viewer-loading")).toBeNull();
    });

    it("shows the error for a source failure and retries it", async () => {
        const retry = jest.fn();
        mockUseSource.mockReturnValue(sourceState({ status: "error", url: null, retry }));
        await render(viewerElement());
        expect(screen.getByTestId("image-viewer-error")).toBeTruthy();
        expect(screen.queryByTestId("image-viewer-image")).toBeNull();
        await act(async () => fireEvent.press(screen.getByTestId("image-viewer-retry")));
        expect(retry).toHaveBeenCalledTimes(1);
    });

    it("shows the error for an invalid attachment without loading", async () => {
        await render(
            viewerElement({
                attachment: {
                    id: "attachment-0",
                    name: "broken.png",
                    mime: "image/png",
                    sizeBytes: 100,
                    url: null,
                },
            }),
        );
        expect(screen.getByTestId("image-viewer-error")).toBeTruthy();
        expect(mockUseSource).toHaveBeenCalledWith(
            expect.objectContaining({ attachmentId: "attachment-0", enabled: false }),
        );
    });

    it("shows download on web and hides it on Android", async () => {
        setPlatform("web");
        const first = await render(viewerElement());
        await act(async () => loadImage());
        const download = screen.getByTestId("image-viewer-download");
        expect(download.props.accessibilityLabel).toBe("Download");
        await act(async () => fireEvent.press(download));
        expect(mockDownload).toHaveBeenCalledWith(
            expect.objectContaining({
                orgId: "org_1",
                conversationId: "conv_1",
                attachmentId: "att_img",
                name: "photo.png",
            }),
        );
        await first.unmount();

        setPlatform("android");
        await render(viewerElement());
        expect(screen.queryByTestId("image-viewer-download")).toBeNull();
    });

    it("closes on Escape on web and calls onRequestClose from the modal", async () => {
        setPlatform("web");
        const listeners: Array<(event: { key: string; preventDefault: () => void }) => void> = [];
        const fakeDocument = {
            addEventListener: (
                type: string,
                listener: (event: { key: string; preventDefault: () => void }) => void,
            ) => {
                if (type === "keydown") listeners.push(listener);
            },
            removeEventListener: (
                type: string,
                listener: (event: { key: string; preventDefault: () => void }) => void,
            ) => {
                if (type !== "keydown") return;
                const index = listeners.indexOf(listener);
                if (index >= 0) listeners.splice(index, 1);
            },
        };
        const hadDocument = Object.prototype.hasOwnProperty.call(globalThis, "document");
        const previous = (globalThis as { document?: unknown }).document;
        (globalThis as { document?: unknown }).document = fakeDocument;
        try {
            const onClose = jest.fn();
            const tree = await render(viewerElement({ onClose }));
            expect(listeners).toHaveLength(1);
            const preventDefault = jest.fn();
            listeners[0]?.({ key: "Enter", preventDefault });
            expect(onClose).not.toHaveBeenCalled();
            listeners[0]?.({ key: "Escape", preventDefault });
            expect(onClose).toHaveBeenCalledTimes(1);
            expect(preventDefault).toHaveBeenCalledTimes(1);
            await tree.unmount();
            expect(listeners).toHaveLength(0);
        } finally {
            if (hadDocument) {
                (globalThis as { document?: unknown }).document = previous;
            } else {
                delete (globalThis as { document?: unknown }).document;
            }
        }
    });

    it("respects the safe-area insets on native controls", async () => {
        setPlatform("ios");
        const insets = { top: 44, right: 0, bottom: 24, left: 0 };
        await render(
            <SafeAreaInsetsContext.Provider value={insets}>
                {viewerElement()}
            </SafeAreaInsetsContext.Provider>,
        );
        const topbar = flattened(screen.getByTestId("image-viewer-topbar").props.style);
        const footer = flattened(screen.getByTestId("image-viewer-footer").props.style);
        expect(topbar.paddingTop).toBe(insets.top + spacing.md);
        expect(footer.paddingBottom).toBe(insets.bottom + spacing.md);
    });

    it("renders nothing when closed", async () => {
        await render(viewerElement({ visible: false }));
        expect(screen.queryByTestId("image-viewer")).toBeNull();
    });
});

function flattened(style: unknown): Record<string, unknown> {
    return StyleSheet.flatten(style as never) as Record<string, unknown>;
}
