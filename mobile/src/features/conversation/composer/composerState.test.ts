import {
    COUNTER_FROM,
    LIMIT_SEND_BYTES,
    WHATSAPP_CUT_CHARS,
    characterCount,
    composerCanSend,
    composerHint,
    composerLocked,
    composerPlaceholderKey,
    composerShowCounter,
    composerTooLong,
    composerWhatsappWarning,
    messageByteLength,
    sendButtonVisible,
    sendLabelKey,
} from "./composerState";

const openFlags = {
    canReply: true,
    closed: false,
    reopenOnSend: false,
    sending: false,
};

describe("composerState", () => {
    it("measures utf-8 bytes and characters", () => {
        expect(messageByteLength("hello")).toBe(5);
        expect(messageByteLength("é")).toBe(2);
        expect(messageByteLength("😀")).toBe(4);
        expect(characterCount("a😀")).toBe(2);
    });

    it("locks from abilities, closed state and sending", () => {
        expect(composerLocked(openFlags)).toBe(false);
        expect(composerLocked({ ...openFlags, canReply: false })).toBe(true);
        expect(composerLocked({ ...openFlags, closed: true })).toBe(true);
        expect(
            composerLocked({ ...openFlags, closed: true, reopenOnSend: true }),
        ).toBe(false);
        expect(composerLocked({ ...openFlags, sending: true })).toBe(true);
    });

    it("only allows send with reply ability, open state, text and under the byte limit", () => {
        expect(composerCanSend(openFlags, "  ")).toBe(false);
        expect(composerCanSend(openFlags, "hello")).toBe(true);
        expect(composerCanSend({ ...openFlags, canReply: false }, "hello")).toBe(false);
        expect(composerCanSend({ ...openFlags, closed: true }, "hello")).toBe(false);
        expect(
            composerCanSend({ ...openFlags, closed: true, reopenOnSend: true }, "hello"),
        ).toBe(true);
        expect(composerCanSend({ ...openFlags, sending: true }, "hello")).toBe(false);
        expect(composerCanSend(openFlags, "a".repeat(LIMIT_SEND_BYTES + 1))).toBe(false);
        expect(composerCanSend(openFlags, "a".repeat(LIMIT_SEND_BYTES))).toBe(true);
    });

    it("selects placeholder, hint and send label keys like the console", () => {
        expect(composerPlaceholderKey({ closed: false, reopenOnSend: false })).toBe(
            "conversation.composerPlaceholder",
        );
        expect(composerPlaceholderKey({ closed: true, reopenOnSend: false })).toBe(
            "conversation.composerClosedPlaceholder",
        );
        expect(composerPlaceholderKey({ closed: true, reopenOnSend: true })).toBe(
            "conversation.composerReopenPlaceholder",
        );

        expect(
            composerHint({
                canReply: true,
                closed: true,
                reopenOnSend: true,
                aiActive: false,
                actorName: "B Operator",
            }),
        ).toEqual({ key: "conversation.composerReopenHint" });
        expect(
            composerHint({
                canReply: true,
                closed: true,
                reopenOnSend: false,
                aiActive: false,
                actorName: "B Operator",
            }),
        ).toEqual({ key: "conversation.closedComposerHint" });
        expect(
            composerHint({
                canReply: false,
                closed: false,
                reopenOnSend: false,
                aiActive: false,
                actorName: "B Operator",
            }),
        ).toEqual({ key: "conversation.readOnlyHint" });
        expect(
            composerHint({
                canReply: true,
                closed: false,
                reopenOnSend: false,
                aiActive: true,
                actorName: "B Operator",
            }),
        ).toEqual({ key: "conversation.composerAssumeHint" });
        expect(
            composerHint({
                canReply: true,
                closed: false,
                reopenOnSend: false,
                aiActive: false,
                actorName: "B Operator",
            }),
        ).toEqual({
            key: "conversation.composerHumanHint",
            params: { name: "B Operator" },
        });

        expect(sendLabelKey({ reopenOnSend: true, aiActive: true })).toBe(
            "conversation.sendAndReopen",
        );
        expect(sendLabelKey({ reopenOnSend: false, aiActive: true })).toBe(
            "conversation.sendAndTakeover",
        );
        expect(sendLabelKey({ reopenOnSend: false, aiActive: false })).toBe(
            "conversation.send",
        );
        expect(sendButtonVisible({ closed: true, reopenOnSend: false })).toBe(false);
        expect(sendButtonVisible({ closed: true, reopenOnSend: true })).toBe(true);
        expect(sendButtonVisible({ closed: false, reopenOnSend: false })).toBe(true);
    });

    it("reports counter, byte limit and whatsapp cut warning", () => {
        expect(composerShowCounter("a".repeat(COUNTER_FROM - 1))).toBe(false);
        expect(composerShowCounter("a".repeat(COUNTER_FROM))).toBe(true);
        expect(composerTooLong("a".repeat(LIMIT_SEND_BYTES + 1))).toBe(true);
        expect(composerTooLong("a".repeat(LIMIT_SEND_BYTES))).toBe(false);
        expect(composerWhatsappWarning("whatsapp", "a".repeat(WHATSAPP_CUT_CHARS))).toBe(
            false,
        );
        expect(
            composerWhatsappWarning("whatsapp", "a".repeat(WHATSAPP_CUT_CHARS + 1)),
        ).toBe(true);
        expect(composerWhatsappWarning("site", "a".repeat(WHATSAPP_CUT_CHARS + 1))).toBe(
            false,
        );
        expect(composerWhatsappWarning("whatsapp", "a".repeat(LIMIT_SEND_BYTES + 1))).toBe(
            false,
        );
    });
});
