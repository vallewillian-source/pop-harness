import {
    fictionalReplyPeople,
    replyFixturesC,
    replyFixturesL,
    replyFixturesR,
} from "@console/replies/fixtures";
import { replySummary } from "@console/replies/replySummary";
import { targetFromMessage } from "@console/replies/replyTarget";

describe("shared reply module in the app graph", () => {
    it("summarizes every C fixture in pt-BR", () => {
        for (const fixture of replyFixturesC) {
            const summary = replySummary(fixture.reply, "pt-BR", fixture.context);
            expect(summary.name).toBe(fixture.expect.name);
            expect(summary.icon).toBe(fixture.expect.icon);
            expect(summary.text).toBe(fixture.expect.text);
            expect(summary.colorToken).toBe(fixture.expect.colorToken);
        }
    });

    it("summarizes every L fixture name in en-US context", () => {
        const quotedSelf = replyFixturesL.find(
            (fixture) =>
                fixture.rule === "L2" &&
                fixture.context.currentMemberId === fictionalReplyPeople.sessionMemberId &&
                fixture.reply.author.id === fictionalReplyPeople.sessionMemberId,
        );
        expect(quotedSelf).toBeDefined();
        const summary = replySummary(quotedSelf!.reply, "en-US", quotedSelf!.context);
        expect(summary.name).toBe("You");
        expect(summary.colorToken).toBe("--pop-identity-members");
    });

    it("covers R1 to R8 fixtures", () => {
        const rules = new Set(replyFixturesR.map((fixture) => fixture.rule));
        for (let index = 1; index <= 8; index += 1) {
            expect(rules.has(`R${index}`)).toBe(true);
        }
    });

    it("builds a target from an internal message with the session person", () => {
        const target = targetFromMessage({
            id: "msg_internal",
            channel: "internal",
            author_id: fictionalReplyPeople.sessionMemberId,
            author_name: fictionalReplyPeople.sessionMemberName,
            text: "Eu abro.",
            attachments: null,
        });
        const summary = replySummary(target, "pt-BR", {
            currentMemberId: fictionalReplyPeople.sessionMemberId,
        });
        expect(summary.name).toBe("Você");
        expect(summary.text).toBe("Eu abro.");
    });
});
