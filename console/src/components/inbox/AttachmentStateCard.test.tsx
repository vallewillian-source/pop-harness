import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setToken } from "../../api/client";
import type { ConversationAttachment } from "../../api/conversation";
import { forceLocale } from "../../i18n";
import { catalogText } from "../../media/mediaText";
import { FakeServer } from "../../testing/server";
import { AttachmentStateCard } from "./AttachmentStateCard";

function attachment(overrides: Partial<ConversationAttachment> = {}): ConversationAttachment {
    return {
        id: "att_1",
        name: "manual.pdf",
        url: null,
        mime: "application/pdf",
        sizeBytes: 2048,
        mediaState: "ready",
        kind: "document",
        ...overrides,
    };
}

const createObjectURL = vi.fn(() => "blob:download-1");
const revokeObjectURL = vi.fn();

beforeEach(() => {
    forceLocale("en-US");
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => "blob:download-1");
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    setToken("poph_test_token");
});

afterEach(() => {
    setToken(null);
    forceLocale("en-US");
});

describe("AttachmentStateCard", () => {
    it("renders the pending card with the file details", () => {
        const { container } = render(
            <ul>
                <AttachmentStateCard
                    kind="pending"
                    attachment={attachment({ mediaState: "pending", name: "photo.jpg", sizeBytes: 4096 })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        const card = screen.getByRole("group", { name: "Downloading file…" });
        expect(card).toHaveAttribute("aria-busy", "true");
        expect(screen.getByText("photo.jpg")).toBeInTheDocument();
        expect(screen.getByText("4 KB")).toBeInTheDocument();
        expect(screen.getByText("Downloading file…")).toBeInTheDocument();
        expect(container.querySelector(".poph-attachment-card--pending")).not.toBeNull();
        expect(screen.queryByRole("button")).toBeNull();
    });

    it("renders the failed card with the media reason", () => {
        render(
            <ul>
                <AttachmentStateCard
                    kind="failed"
                    attachment={attachment({
                        mediaState: "failed",
                        mediaReason: "expired",
                        name: "video.mp4",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        const card = screen.getByRole("group", { name: "Could not download the file" });
        expect(card).toHaveTextContent("Could not download the file");
        expect(screen.getByText("The file expired on WhatsApp")).toBeInTheDocument();
        expect(screen.getByText("video.mp4")).toBeInTheDocument();
        expect(screen.queryByRole("button")).toBeNull();
    });

    it("does not repeat the title when the reason maps to the same sentence", () => {
        render(
            <ul>
                <AttachmentStateCard
                    kind="failed"
                    attachment={attachment({
                        mediaState: "failed",
                        mediaReason: "download_failed",
                        name: "video.mp4",
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(screen.getAllByText("Could not download the file")).toHaveLength(1);
    });

    it("renders the dangerous file warning with download only", async () => {
        const server = new FakeServer()
            .respond("GET", "/conversations/conv_1/attachments/att_1", {
                status: 200,
                text: "exe-bytes",
                headers: { "content-type": "application/octet-stream" },
            })
            .install();
        const clicks: Array<{ href: string; download: string }> = [];
        vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function capture(
            this: HTMLAnchorElement,
        ) {
            clicks.push({ href: this.href, download: this.download });
        });
        const user = userEvent.setup();
        const { container } = render(
            <ul>
                <AttachmentStateCard
                    kind="dangerous"
                    attachment={attachment({
                        name: "setup.exe",
                        mime: "application/octet-stream",
                        dangerous: true,
                        sizeBytes: 2048,
                    })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );

        expect(
            screen.getByRole("group", { name: "This file type can be dangerous" }),
        ).toBeInTheDocument();
        expect(screen.getByText("This file type can be dangerous")).toBeInTheDocument();
        expect(screen.getByText("Available for download only")).toBeInTheDocument();
        expect(screen.getByText("setup.exe")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Download" })).toBeInTheDocument();
        expect(screen.queryByRole("img")).toBeNull();
        expect(container.querySelector("audio")).toBeNull();

        await user.click(screen.getByRole("button", { name: "Download" }));
        await waitFor(() =>
            expect(server.callsFor("GET", "/attachments/att_1")).toHaveLength(1),
        );
        expect(server.callsFor("GET", "/attachments/att_1")[0]?.headers["authorization"]).toBe(
            "Bearer poph_test_token",
        );
        expect(clicks).toEqual([{ href: "blob:download-1", download: "setup.exe" }]);
    });

    it("shows a download failure on the dangerous card", async () => {
        new FakeServer()
            .respond("GET", "/attachments/att_1", {
                status: 503,
                body: { code: "storage_unavailable", message: "down" },
            })
            .install();
        const user = userEvent.setup();
        render(
            <ul>
                <AttachmentStateCard
                    kind="dangerous"
                    attachment={attachment({ name: "setup.exe", dangerous: true })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        await user.click(screen.getByRole("button", { name: "Download" }));
        expect(await screen.findByRole("alert")).toHaveTextContent(
            "Could not download setup.exe.",
        );
    });

    it("translates the cards in pt-BR", () => {
        forceLocale("pt-BR");
        const { rerender } = render(
            <ul>
                <AttachmentStateCard
                    kind="pending"
                    attachment={attachment({ mediaState: "pending" })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(
            screen.getByText(catalogText("pt-BR", "conversation.media.state.pending")),
        ).toBeInTheDocument();

        rerender(
            <ul>
                <AttachmentStateCard
                    kind="dangerous"
                    attachment={attachment({ dangerous: true, name: "script.sh" })}
                    orgId="org_1"
                    conversationId="conv_1"
                />
            </ul>,
        );
        expect(
            screen.getByText(catalogText("pt-BR", "conversation.media.dangerous.warning")),
        ).toBeInTheDocument();
        expect(
            screen.getAllByText(catalogText("pt-BR", "conversation.media.dangerous.downloadOnly"))
                .length,
        ).toBeGreaterThan(0);
        expect(
            screen.getByRole("button", {
                name: catalogText("pt-BR", "conversation.media.player.download"),
            }),
        ).toBeInTheDocument();
    });
});
