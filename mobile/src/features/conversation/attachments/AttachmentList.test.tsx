jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import type { ConversationAttachment } from "@console/api/conversation";
import { setToken } from "@console/api/client";
import { configurePlatform, platform } from "@console/platform";
import { I18nProvider, setLocale } from "../../../i18n";
import { controlBackground, darkTokens, ThemeProvider } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { AttachmentList } from "./AttachmentList";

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

async function renderList(attachments: ConversationAttachment[]) {
    return render(
        <ThemeProvider>
            <I18nProvider>
                <AttachmentList
                    orgId="org_1"
                    conversationId="conv_1"
                    attachments={attachments}
                />
            </I18nProvider>
        </ThemeProvider>,
    );
}

const mockDownload = jest.fn();

beforeEach(() => {
    setLocale("en-US");
    setToken(null);
    mockDownload.mockReset();
    configurePlatform({ download: mockDownload });
});

afterEach(() => {
    configurePlatform({ download: () => undefined });
});

describe("AttachmentList", () => {
    it("renders an image thumbnail and a file row with names and sizes", async () => {
        await renderList([
            attachment({ id: "att_img", name: "photo.png", mime: "image/png", sizeBytes: 2048 }),
            attachment({
                id: "att_pdf",
                name: "exam.pdf",
                mime: "application/pdf",
                sizeBytes: 4096,
            }),
        ]);

        expect(screen.getByTestId("attachment-image-att_img")).toBeTruthy();
        expect(screen.getByTestId("attachment-image-att_img").props.accessibilityLabel).toBe(
            "photo.png",
        );
        expect(screen.getByTestId("attachment-image-att_img").props.source).toMatchObject({
            uri: "/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_img",
        });
        expect(screen.getByTestId("attachment-name-att_img").props.children).toBe("photo.png");
        expect(screen.getByText("2 KB")).toBeTruthy();
        expect(screen.getByTestId("attachment-name-att_pdf").props.children).toBe("exam.pdf");
        expect(screen.getByText("4 KB")).toBeTruthy();
    });

    it("downloads files and images through the platform download seam", async () => {
        await renderList([
            attachment({ id: "att_img", name: "photo.png", mime: "image/png" }),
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

        await fireEvent.press(screen.getByTestId("attachment-image-button-att_img"));
        await waitFor(() =>
            expect(mockDownload).toHaveBeenCalledWith(
                "/admin/v1/orgs/org_1/conversations/conv_1/attachments/att_img",
                "photo.png",
            ),
        );
        expect(platform().download).toBe(mockDownload);
    });

    it("shows the unavailable state without a download action for an invalid id", async () => {
        await renderList([
            attachment({ id: "attachment-0", name: "missing.png", mime: "image/png" }),
            attachment({ id: "", name: "missing.pdf", mime: "application/pdf" }),
        ]);

        expect(screen.getAllByText("File unavailable")).toHaveLength(2);
        expect(screen.getByTestId("attachment-image-error-attachment-0")).toBeTruthy();
        expect(screen.getByTestId("attachment-error-")).toBeTruthy();
        expect(screen.queryByTestId("attachment-image-attachment-0")).toBeNull();
        expect(screen.queryByTestId("attachment-download-attachment-0")).toBeNull();
        await fireEvent.press(screen.getByTestId("attachment-image-retry-attachment-0"));
        expect(screen.getAllByText("File unavailable")).toHaveLength(2);
    });

    it("marks an image as failed when the image fails to render", async () => {
        await renderList([attachment({ id: "att_img", name: "broken.png", mime: "image/png" })]);
        await fireEvent(screen.getByTestId("attachment-image-att_img"), "error");
        expect(screen.getByTestId("attachment-image-error-att_img")).toBeTruthy();
        expect(screen.getByText("File unavailable")).toBeTruthy();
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
        expect(flattenedStyle(imageCard.props.style).backgroundColor).toBe(
            controlBackground("card", "dark", "rest"),
        );
        const imageButton = screen.getByTestId("attachment-image-button-att_img");
        expect(positiveBorderWidths(imageButton.props.style)).toEqual([]);
        expect(flattenedStyle(imageButton.props.style).backgroundColor).toBe(
            darkTokens.popSurfaceCard,
        );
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
