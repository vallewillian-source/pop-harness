import { describe, expect, it } from "vitest";
import { replyPlainText, targetFromMessage } from "./replyTarget";
import type { ReplySourceMessage } from "./types";

describe("replyPlainText", () => {
    it("returns an empty string for absent text", () => {
        expect(replyPlainText(null)).toBe("");
        expect(replyPlainText(undefined)).toBe("");
        expect(replyPlainText("")).toBe("");
    });

    it("strips markdown and whatsapp emphasis", () => {
        expect(replyPlainText("**bold words**")).toBe("bold words");
        expect(replyPlainText("*bold words*")).toBe("bold words");
        expect(replyPlainText("_italic words_")).toBe("italic words");
        expect(replyPlainText("~~old price~~")).toBe("old price");
        expect(replyPlainText("__strong__ and *soft*")).toBe("strong and soft");
    });

    it("keeps asterisks that are not emphasis", () => {
        expect(replyPlainText("2 * 3 = 6")).toBe("2 * 3 = 6");
        expect(replyPlainText("file_name_here")).toBe("file_name_here");
        expect(replyPlainText("#promo hoje")).toBe("#promo hoje");
    });

    it("strips list markers and quote markers keeping the items", () => {
        expect(replyPlainText("- first\n- second")).toBe("first second");
        expect(replyPlainText("* first\n* second")).toBe("first second");
        expect(replyPlainText("1. first\n2. second")).toBe("first second");
        expect(replyPlainText("> quoted line")).toBe("quoted line");
    });

    it("turns links into their label and autolinks into the address", () => {
        expect(replyPlainText("see [the table](https://example.invalid/table)")).toBe(
            "see the table",
        );
        expect(replyPlainText("see <https://example.invalid/table>")).toBe(
            "see https://example.invalid/table",
        );
        expect(replyPlainText("![label](https://example.invalid/i.png)")).toBe("label");
    });

    it("turns code into plain text", () => {
        expect(replyPlainText("use `reply_to` here")).toBe("use reply_to here");
        expect(replyPlainText("```\nconst total = 289;\n```")).toBe("const total = 289;");
    });

    it("turns line breaks into single spaces and collapses whitespace", () => {
        expect(replyPlainText("first line\nsecond line\r\nthird")).toBe(
            "first line second line third",
        );
        expect(replyPlainText("  spaced   out  ")).toBe("spaced out");
    });
});

function message(partial: Partial<ReplySourceMessage>): ReplySourceMessage {
    return {
        id: "msg_1",
        direction: "in",
        origin: "whatsapp",
        role: "user",
        author_id: null,
        author_name: "Ana Paula Ribeiro",
        text: "Tem em azul?",
        attachments: null,
        ...partial,
    };
}

describe("targetFromMessage", () => {
    it("builds a text target from an incoming message", () => {
        const target = targetFromMessage(message({ text: "**Tem em azul?**" }));
        expect(target.message_id).toBe("msg_1");
        expect(target.kind).toBe("text");
        expect(target.text).toBe("Tem em azul?");
        expect(target.author).toEqual({
            kind: "contact",
            id: null,
            name: "Ana Paula Ribeiro",
            participant_number: null,
        });
    });

    it("uses the fallback author name for incoming messages without one", () => {
        const target = targetFromMessage(message({ author_name: null }), {
            fallbackAuthorName: "Ana Paula Ribeiro",
        });
        expect(target.author.name).toBe("Ana Paula Ribeiro");
    });

    it("builds an image target from the first attachment caption", () => {
        const target = targetFromMessage(
            message({
                text: "É esta aqui?",
                attachments: [
                    { id: "att_1", name: "photo.jpg", mime: "image/jpeg", kind: "image" },
                    { id: "att_2", name: "second.jpg", mime: "image/jpeg", kind: "image" },
                ],
            }),
        );
        expect(target.kind).toBe("image");
        expect(target.text).toBe("É esta aqui?");
        expect(target.file_name).toBe("photo.jpg");
    });

    it("detects gif, sticker, video and document from attachment kind or mime", () => {
        expect(
            targetFromMessage(
                message({ attachments: [{ kind: "image", mime: "image/gif" }] }),
            ).kind,
        ).toBe("gif");
        expect(
            targetFromMessage(message({ attachments: [{ kind: "sticker" }] })).kind,
        ).toBe("sticker");
        expect(
            targetFromMessage(
                message({ attachments: [{ mime: "video/mp4", duration_ms: 18_000 }] }),
            ).kind,
        ).toBe("video");
        expect(
            targetFromMessage(
                message({ attachments: [{ mime: "application/pdf", name: "tabela.pdf" }] }),
            ).kind,
        ).toBe("document");
    });

    it("marks voice attachments as voice and never copies the transcription", () => {
        const target = targetFromMessage(
            message({
                text: null,
                attachments: [
                    {
                        kind: "audio",
                        voice: true,
                        durationMs: 32_000,
                        transcription_text: "spoken words that must not leak",
                    },
                ],
            }),
        );
        expect(target.kind).toBe("voice");
        expect(target.duration_ms).toBe(32_000);
        expect(target.text).toBeNull();
    });

    it("marks a plain audio attachment as audio with its duration", () => {
        const target = targetFromMessage(
            message({
                text: null,
                attachments: [{ kind: "audio", duration_ms: 185_000 }],
            }),
        );
        expect(target.kind).toBe("audio");
        expect(target.duration_ms).toBe(185_000);
    });

    it("marks password-protected documents as protected", () => {
        const target = targetFromMessage(
            message({
                text: null,
                attachments: [
                    {
                        kind: "document",
                        name: "exame.pdf",
                        extraction_reason: "password",
                    },
                ],
            }),
        );
        expect(target.kind).toBe("document");
        expect(target.protected).toBe(true);
        expect(target.file_name).toBe("exame.pdf");
    });

    it("builds a member target from an internal message", () => {
        const target = targetFromMessage({
            id: "msg_internal",
            channel: "internal",
            author_id: "user_leo",
            author_name: "Léo Mendes",
            text: "Quem abre a loja no sábado?",
            attachments: null,
        });
        expect(target.author).toEqual({
            kind: "member",
            id: "user_leo",
            name: "Léo Mendes",
            participant_number: null,
        });
        expect(target.kind).toBe("text");
    });

    it("builds account and agent targets from origin", () => {
        const account = targetFromMessage(
            message({ direction: "out", origin: "device", author_name: null }),
        );
        expect(account.author.kind).toBe("account");

        const agent = targetFromMessage(
            message({ direction: "out", origin: "agent", author_name: "Bia" }),
        );
        expect(agent.author.kind).toBe("agent");
        expect(agent.author.name).toBe("Bia");
    });

    it("builds a member target from a human outgoing message", () => {
        const target = targetFromMessage(
            message({
                direction: "out",
                origin: "human",
                author_id: "user_marina",
                author_name: "Marina Souza",
            }),
        );
        expect(target.author.kind).toBe("member");
        expect(target.author.id).toBe("user_marina");
    });

    it("accepts wrapped attachment lists", () => {
        const target = targetFromMessage(
            message({
                text: null,
                attachments: { items: [{ kind: "document", name: "pedido.xlsx" }] },
            }),
        );
        expect(target.kind).toBe("document");
        expect(target.file_name).toBe("pedido.xlsx");
    });
});
