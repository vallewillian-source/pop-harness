import { describe, expect, it } from "vitest";
import {
    fictionalReplyPeople,
    replyFixturesC,
    replyFixturesL,
    replyFixturesR,
} from "./fixtures";
import { replyDurationSuffix, replySummary } from "./replySummary";
import type { MessageReply } from "./types";

function reply(partial: Partial<MessageReply>): MessageReply {
    return {
        message_id: "msg_1",
        state: "linked",
        author: { kind: "contact", id: null, name: "Ana Paula Ribeiro", participant_number: null },
        kind: "text",
        text: "Tem em azul?",
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
        delivery: null,
        ...partial,
    };
}

describe("reply fixtures coverage", () => {
    it("covers every C rule from C1 to C14", () => {
        const rules = new Set(replyFixturesC.map((fixture) => fixture.rule));
        for (let index = 1; index <= 14; index += 1) {
            expect(rules.has(`C${index}`), `C${index}`).toBe(true);
        }
    });

    it("covers every L rule from L1 to L10 and the unknown author", () => {
        const rules = new Set(replyFixturesL.map((fixture) => fixture.rule));
        for (let index = 1; index <= 10; index += 1) {
            expect(rules.has(`L${index}`), `L${index}`).toBe(true);
        }
        expect(rules.has("unknown")).toBe(true);
    });

    it("covers every R rule from R1 to R8", () => {
        const rules = new Set(replyFixturesR.map((fixture) => fixture.rule));
        for (let index = 1; index <= 8; index += 1) {
            expect(rules.has(`R${index}`), `R${index}`).toBe(true);
        }
    });
});

describe("replySummary C rules in pt-BR", () => {
    it.each(replyFixturesC)("$rule $title", (fixture) => {
        const summary = replySummary(fixture.reply, "pt-BR", fixture.context);
        expect(summary.name).toBe(fixture.expect.name);
        expect(summary.icon).toBe(fixture.expect.icon);
        expect(summary.text).toBe(fixture.expect.text);
        expect(summary.label).toBe(fixture.expect.label);
        expect(summary.duration).toBe(fixture.expect.duration);
        expect(summary.colorToken).toBe(fixture.expect.colorToken);
        expect(summary.isUnavailable).toBe(fixture.expect.isUnavailable ?? false);
    });
});

describe("replySummary L rules in pt-BR", () => {
    it.each(replyFixturesL)("$rule $title", (fixture) => {
        const summary = replySummary(fixture.reply, "pt-BR", fixture.context);
        expect(summary.name).toBe(fixture.expectName);
        expect(summary.colorToken).toBe(fixture.expectColorToken);
    });
});

describe("replySummary R rules in pt-BR", () => {
    it.each(replyFixturesR)("$rule $title", (fixture) => {
        const summary = replySummary(fixture.reply, "pt-BR", fixture.context);
        expect(summary.name).toBe(fixture.expect.name);
        expect(summary.icon).toBe(fixture.expect.icon);
        expect(summary.text).toBe(fixture.expect.text);
    });
});

describe("replySummary locales and names", () => {
    it("labels media kinds in en-US through the current keys", () => {
        const photo = reply({ kind: "image", text: null });
        expect(replySummary(photo, "en-US").text).toBe("Photo");
        expect(replySummary(photo, "en-US").label).toBe("Photo");

        const voice = reply({ kind: "voice", text: null, duration_ms: 32_000 });
        const voiceSummary = replySummary(voice, "en-US");
        expect(voiceSummary.text).toBe("Voice message");
        expect(voiceSummary.duration).toBe("0:32");

        const gif = reply({ kind: "gif", text: null });
        expect(replySummary(gif, "en-US").text).toBe("GIF");
        expect(replySummary(gif, "pt-BR").text).toBe("GIF");
    });

    it("shows the device names in en-US", () => {
        const account = reply({
            author: { kind: "account", id: null, name: null, participant_number: null },
            kind: "document",
            text: null,
            file_name: "contrato.pdf",
        });
        expect(replySummary(account, "en-US", { isOwnerPersonalLine: true }).name).toBe(
            "You (from the phone)",
        );
        expect(replySummary(account, "en-US", { isOwnerPersonalLine: false }).name).toBe("Via device");
        expect(replySummary(account, "pt-BR", {}).name).toBe("Via aparelho");
    });

    it("shows the unavailable original in en-US without a name", () => {
        const summary = replySummary(
            reply({
                author: { kind: "unknown", id: null, name: null, participant_number: null },
                kind: "other",
                text: null,
                state: "missing",
                message_id: null,
            }),
            "en-US",
        );
        expect(summary.isUnavailable).toBe(true);
        expect(summary.name).toBeNull();
        expect(summary.text).toBe("Original message unavailable");
        expect(summary.icon).toBeNull();
    });

    it("shows you only when the member id matches the session member", () => {
        const member = {
            kind: "member",
            id: fictionalReplyPeople.sessionMemberId,
            name: fictionalReplyPeople.sessionMemberName,
            participant_number: null,
        };
        expect(
            replySummary(reply({ author: member }), "pt-BR", {
                currentMemberId: fictionalReplyPeople.sessionMemberId,
            }).name,
        ).toBe("Você");
        expect(
            replySummary(reply({ author: member }), "en-US", {
                currentMemberId: fictionalReplyPeople.sessionMemberId,
            }).name,
        ).toBe("You");
        expect(replySummary(reply({ author: member }), "pt-BR", {}).name).toBe("Marina Souza");
        expect(
            replySummary(reply({ author: member }), "pt-BR", {
                currentMemberId: fictionalReplyPeople.otherMemberId,
            }).name,
        ).toBe("Marina Souza");
    });

    it("falls back to the assistant name when the agent name is missing", () => {
        const summary = replySummary(
            reply({
                author: { kind: "agent", id: null, name: null, participant_number: null },
            }),
            "pt-BR",
        );
        expect(summary.name).toBe("Assistente IA");
        expect(summary.colorToken).toBe("--pop-info-strong");
    });

    it("keeps an unsupported type with a named author as a label, not unavailable", () => {
        const summary = replySummary(reply({ kind: "other", text: null }), "pt-BR");
        expect(summary.isUnavailable).toBe(false);
        expect(summary.text).toBe("Mensagem não compatível");
        expect(summary.name).toBe("Ana Paula Ribeiro");
    });

    it("normalizes an unknown kind string to other", () => {
        const summary = replySummary(reply({ kind: "hologram", text: null }), "pt-BR");
        expect(summary.kind).toBe("other");
        expect(summary.icon).toBe("other");
    });

    it("returns an empty duration for absent or invalid durations", () => {
        expect(replySummary(reply({ kind: "audio", text: null }), "pt-BR").duration).toBe("");
        expect(
            replySummary(reply({ kind: "audio", text: null, duration_ms: -1 }), "pt-BR").duration,
        ).toBe("");
    });

    it("plainifies stored text before showing it", () => {
        const summary = replySummary(
            reply({ kind: "text", text: "**Tem em azul?**\nMe manda o link [aqui](https://example.invalid)." }),
            "pt-BR",
        );
        expect(summary.text).toBe("Tem em azul? Me manda o link aqui.");
    });

    it("separates duration with a dot only when there is a caption", () => {
        const video = (text: string | null) => reply({ kind: "video", text, duration_ms: 18_000 });
        const videoSummary = replySummary(video(null), "pt-BR");
        expect(replyDurationSuffix(videoSummary)).toBe(" 0:18");
        expect(replyDurationSuffix(replySummary(video("Demonstração"), "pt-BR"))).toBe(
            " · 0:18",
        );
        expect(
            replyDurationSuffix(replySummary(reply({ kind: "voice", duration_ms: 32_000 }), "pt-BR")),
        ).toBe(" 0:32");
        expect(
            replyDurationSuffix(
                replySummary(reply({ kind: "audio", duration_ms: 185_000 }), "pt-BR"),
            ),
        ).toBe(" 3:05");
        expect(replyDurationSuffix(replySummary(reply({ kind: "text", text: "Oi" }), "pt-BR"))).toBe(
            "",
        );
    });

    it("never shows a transcription stored as text of a voice quote", () => {
        const summary = replySummary(
            reply({ kind: "voice", text: "spoken words", duration_ms: 32_000 }),
            "pt-BR",
        );
        expect(summary.text).toBe("Nota de voz");
    });
});
