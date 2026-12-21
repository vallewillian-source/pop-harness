import {
    assistantLevelFor,
    conversationBotContext,
    peekPendingBotContext,
    resetPendingBotContexts,
    setPendingBotContext,
    takePendingBotContext,
} from "./botContext";

beforeEach(() => {
    resetPendingBotContexts();
});

describe("bot context", () => {
    it("maps session levels to assistant levels", () => {
        expect(assistantLevelFor("read")).toBe("read");
        expect(assistantLevelFor("write")).toBe("write");
        expect(assistantLevelFor("admin")).toBe("admin");
        expect(assistantLevelFor("platform")).toBe("admin");
    });

    it("builds the conversation portrait with the Console grammar", () => {
        expect(conversationBotContext("conv_1", "write")).toBe(
            [
                '@screen inbox.conversation scope="conversation:conv_1" (lvl write)',
                "nav inbox agents knowledge channels team products company help",
            ].join("\n"),
        );
        expect(conversationBotContext("conv_2", "read")).toBe(
            [
                '@screen inbox.conversation scope="conversation:conv_2" (lvl read)',
                "nav inbox help",
            ].join("\n"),
        );
        expect(conversationBotContext("conv_3", "admin")).toBe(
            [
                '@screen inbox.conversation scope="conversation:conv_3" (lvl admin)',
                "nav inbox agents knowledge channels team products company help",
            ].join("\n"),
        );
    });

    it("keeps the pending context per thread and consumes it once", () => {
        setPendingBotContext("t1", "first context");
        setPendingBotContext("t2", "second context");
        expect(peekPendingBotContext("t1")).toBe("first context");
        expect(takePendingBotContext("t1")).toBe("first context");
        expect(peekPendingBotContext("t1")).toBeNull();
        expect(takePendingBotContext("t1")).toBeNull();
        expect(takePendingBotContext("t2")).toBe("second context");
    });
});
