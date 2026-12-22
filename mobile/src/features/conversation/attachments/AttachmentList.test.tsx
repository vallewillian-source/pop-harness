jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { Platform } from "react-native";
import type { ConversationAttachment } from "@console/api/conversation";
import { setToken } from "@console/api/client";
import { configurePlatform } from "@console/platform";
import { I18nProvider, setLocale } from "../../../i18n";
import { controlBackground, darkTokens, ThemeProvider } from "../../../theme";
import { AppText } from "../../../ui";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { AttachmentList, type AttachmentListProps } from "./AttachmentList";
import { clearImageSizeCache, IMAGE_GAP, IMAGE_MARGIN, IMAGE_RADIUS } from "./imageLayout";

const originalOS = Platform.OS;

function setPlatform(os: string): void {
    Object.defineProperty(Platform, "OS", { value: os, configurable: true });
}

function attachment(
    overrides: Partial<ConversationAttachment> = {},
): ConversationAttachment {
    return {
        id: "att_1",
        name: "photo.png",
        mime: "image/png",
        sizeBytes: 2048,
        url: null,
        ...overrides,
    };
}

function element(overrides: Partial<AttachmentListProps> = {}) {
    return (
        <ThemeProvider>
            <I18nProvider>
                <AttachmentList
                    orgId="org_1"
                    conversationId="conv_1"
                    attachments={[]}
                    {...overrides}
                />
            </I18nProvider>
        </ThemeProvider>
    );
}

async function renderList(
    attachments: ConversationAttachment[],
    overrides: Partial<AttachmentListProps> = {},
) {
    return render(element({ attachments, ...overrides }));
}

async function loadImage(id: string, width = 400, height = 300) {
    await fireEvent(screen.getByTestId(`attachment-image-${id}`), "load", {
        nativeEvent: { source: { width, height } },
    });
}

const mockDownload = jest.fn();

beforeEach(() => {
    setPlatform(originalOS);
    setLocale("en-US");
    setToken(null);
    clearImageSizeCache();
    mockDownload.mockReset();
    configurePlatform({ download: mockDownload });
});

afterEach(() => {
    setPlatform(originalOS);
    configurePlatform({ download: () => undefined });
});

describe("AttachmentList", () => {
    it("renders an image bubble without the file name row and a file row with name and size", async () => {
        await renderList([
            attachment({ id: "att_img", name: "photo.png", mime: "image/png", sizeBytes: 2048 }),
            attachment({
                id: "att_pdf",
                name: "exam.pdf",
                mime: "application/pdf",
                sizeBytes: 4096,
            }),
        ]);

        const image = screen.getByTestId("attachment-image-att_img");
        expect(image.props.accessibilityLabel).toBe("photo.png");
        expect(image.props.source).toMatchObject({
            uri: "/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_img",
        });
        expect(screen.queryByTestId("attachment-name-att_img")).toBeNull();
        expect(screen.queryByTestId("attachment-download-att_img")).toBeNull();
        expect(screen.getByTestId("attachment-image-loading-att_img")).toBeTruthy();
        const loading = screen.getByTestId("attachment-image-loading-att_img");
        expect(loading.props.accessibilityLabel).toBe("Loading image photo.png");
        expect(loading.props.accessibilityState).toEqual({ busy: true });

        await loadImage("att_img", 400, 300);
        expect(screen.queryByTestId("attachment-image-loading-att_img")).toBeNull();
        expect(flattenedStyle(screen.getByTestId("attachment-image-att_img").props.style)).toMatchObject({
            width: 240,
            height: 180,
            opacity: 1,
        });
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-button-att_img").props.style),
        ).toMatchObject({ width: 240, height: 180 });
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-card-att_img").props.style).borderRadius,
        ).toBe(IMAGE_RADIUS);
        expect(screen.getByTestId("attachment-name-att_pdf").props.children).toBe("exam.pdf");
        expect(screen.getByText("4 KB")).toBeTruthy();
    });

    it("opens the viewer when the image is pressed instead of downloading", async () => {
        await renderList(
            [attachment({ id: "att_img", name: "photo.png", mime: "image/png" })],
            { authorName: "Maria", timeLabel: "14:32" },
        );
        expect(screen.queryByTestId("image-viewer")).toBeNull();
        await fireEvent.press(screen.getByTestId("attachment-image-button-att_img"));
        expect(screen.getByTestId("image-viewer")).toBeTruthy();
        expect(screen.getByTestId("image-viewer-author").props.children).toBe("Maria · 14:32");
        expect(screen.getByTestId("image-viewer-caption").props.children).toBe("photo.png · 2 KB");
        expect(mockDownload).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("image-viewer-close"));
        expect(screen.queryByTestId("image-viewer")).toBeNull();
    });

    it("downloads files through the platform download seam", async () => {
        await renderList([
            attachment({
                id: "att_pdf",
                name: "exam.pdf",
                mime: "application/pdf",
            }),
        ]);

        await fireEvent.press(screen.getByTestId("attachment-download-att_pdf"));
        await waitFor(() =>
            expect(mockDownload).toHaveBeenCalledWith(
                "/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_pdf",
                "exam.pdf",
            ),
        );
    });

    it("shows the error tile with icon and retry in the bubble and recovers on retry", async () => {
        await renderList([attachment({ id: "att_img", name: "broken.png", mime: "image/png" })]);
        await fireEvent(screen.getByTestId("attachment-image-att_img"), "error");
        expect(screen.getByTestId("attachment-image-error-att_img")).toBeTruthy();
        expect(screen.getByText("Could not load the image")).toBeTruthy();
        expect(screen.getByText("Try again")).toBeTruthy();
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-error-att_img").props.style),
        ).toMatchObject({ width: 240, height: 120 });
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-card-att_img").props.style)
                .backgroundColor,
        ).toBe(darkTokens.popDangerSoft);

        await fireEvent.press(screen.getByTestId("attachment-image-retry-att_img"));
        expect(screen.queryByTestId("attachment-image-error-att_img")).toBeNull();
        expect(screen.getByTestId("attachment-image-loading-att_img")).toBeTruthy();
        await loadImage("att_img", 300, 400);
        expect(screen.queryByTestId("attachment-image-loading-att_img")).toBeNull();
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-button-att_img").props.style),
        ).toMatchObject({ width: 240, height: 320 });
    });

    it("shows the unavailable state for invalid ids while keeping file rows distinct", async () => {
        await renderList([
            attachment({ id: "attachment-0", name: "missing.png", mime: "image/png" }),
            attachment({ id: "", name: "missing.pdf", mime: "application/pdf" }),
        ]);

        expect(screen.getByTestId("attachment-image-error-attachment-0")).toBeTruthy();
        expect(screen.getByText("Could not load the image")).toBeTruthy();
        expect(screen.getByTestId("attachment-error-")).toBeTruthy();
        expect(screen.getByText("File unavailable")).toBeTruthy();
        expect(screen.queryByTestId("attachment-image-attachment-0")).toBeNull();
        expect(screen.queryByTestId("attachment-download-attachment-0")).toBeNull();
        expect(screen.queryByTestId("attachment-download-")).toBeNull();
        await fireEvent.press(screen.getByTestId("attachment-image-retry-attachment-0"));
        expect(screen.getByTestId("attachment-image-error-attachment-0")).toBeTruthy();
    });

    it("respects the inner bubble width and stacks two images with 4 between", async () => {
        await renderList(
            [
                attachment({ id: "att_one", name: "one.png", mime: "image/png" }),
                attachment({ id: "att_two", name: "two.png", mime: "image/png" }),
            ],
            { innerWidth: 208 },
        );
        await loadImage("att_one", 400, 300);
        await loadImage("att_two", 300, 400);
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-button-att_one").props.style),
        ).toMatchObject({ width: 200, height: 150 });
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-button-att_two").props.style),
        ).toMatchObject({ width: 200, height: 267 });
        const card = screen.getByTestId("attachment-image-card-att_one").parent;
        expect(card).toBeTruthy();
        const oneCard = screen.getByTestId("attachment-image-card-att_one");
        const twoCard = screen.getByTestId("attachment-image-card-att_two");
        expect(oneCard.parent).toBe(twoCard.parent);
        const stack = flattenedStyle(oneCard.parent?.props.style);
        expect(stack.gap).toBe(IMAGE_GAP);
        expect(stack.padding).toBe(IMAGE_MARGIN);
    });

    it("places the caption below the image at the image width", async () => {
        await renderList(
            [
                attachment({ id: "att_small", name: "small.png", mime: "image/png" }),
            ],
            {
                innerWidth: 240,
                caption: <AppText testID="caption-text">Photo caption</AppText>,
            },
        );
        await loadImage("att_small", 40, 40);
        expect(screen.getByText("Photo caption")).toBeTruthy();
        await waitFor(() =>
            expect(
                flattenedStyle(screen.getByTestId("attachment-caption-att_small").props.style).width,
            ).toBe(120),
        );
        expect(
            flattenedStyle(screen.getByTestId("attachment-image-button-att_small").props.style),
        ).toMatchObject({ width: 120, height: 120 });
        const caption = screen.getByTestId("attachment-caption-att_small");
        const imageCard = screen.getByTestId("attachment-image-card-att_small");
        expect(caption.parent).toBe(imageCard.parent);
    });

    it("renders mixed image and PDF attachments without widening the bubble", async () => {
        await renderList([
            attachment({ id: "att_img", name: "photo.png", mime: "image/png" }),
            attachment({ id: "att_pdf", name: "exam.pdf", mime: "application/pdf" }),
        ]);
        await loadImage("att_img", 400, 300);
        expect(screen.getByTestId("attachment-image-card-att_img")).toBeTruthy();
        expect(screen.getByTestId("attachment-file-att_pdf")).toBeTruthy();
        expect(screen.getByTestId("attachment-download-att_pdf")).toBeTruthy();
        expect(
            flattenedStyle(screen.getByTestId("attachment-file-att_pdf").props.style),
        ).toMatchObject({ maxWidth: "100%", minWidth: 0 });
        expect(screen.queryByTestId("attachment-name-att_img")).toBeNull();
        expect(screen.getByText("exam.pdf")).toBeTruthy();
    });

    it("truncates long file names without widening the row", async () => {
        const longName = `${"a".repeat(120)}.pdf`;
        await renderList([
            attachment({ id: "att_long", name: longName, mime: "application/pdf" }),
        ]);
        const name = screen.getByTestId("attachment-name-att_long");
        expect(name.props.numberOfLines).toBe(1);
        expect(name.props.children).toBe(longName);
        expect(flattenedStyle(name.props.style)).toMatchObject({
            flexShrink: 1,
            minWidth: 0,
        });
        const fileRow = screen.getByTestId("attachment-file-att_long");
        expect(flattenedStyle(fileRow.props.style)).toMatchObject({
            maxWidth: "100%",
            minWidth: 0,
        });
    });

    it("renders borderless attachment cards with card-plane fills and danger backgrounds", async () => {
        await renderList([
            attachment({ id: "att_img", name: "photo.png", mime: "image/png" }),
            attachment({ id: "att_pdf", name: "exam.pdf", mime: "application/pdf" }),
            attachment({ id: "attachment-0", name: "missing.png", mime: "image/png" }),
            attachment({ id: "", name: "missing.pdf", mime: "application/pdf" }),
        ]);
        const imageCard = screen.getByTestId("attachment-image-card-att_img");
        expect(positiveBorderWidths(imageCard.props.style)).toEqual([]);
        expect(flattenedStyle(imageCard.props.style).backgroundColor).toBe(darkTokens.popSurfaceCard);
        const imageButton = screen.getByTestId("attachment-image-button-att_img");
        expect(positiveBorderWidths(imageButton.props.style)).toEqual([]);
        const fileCard = screen.getByTestId("attachment-file-att_pdf");
        expect(positiveBorderWidths(fileCard.props.style)).toEqual([]);
        expect(flattenedStyle(fileCard.props.style).backgroundColor).toBe(
            controlBackground("card", "dark", "rest"),
        );
        for (const id of ["attachment-image-card-attachment-0", "attachment-file-"]) {
            const failedCard = screen.getByTestId(id);
            expect(positiveBorderWidths(failedCard.props.style)).toEqual([]);
            expect(flattenedStyle(failedCard.props.style).backgroundColor).toBe(
                darkTokens.popDangerSoft,
            );
        }
    });
});
