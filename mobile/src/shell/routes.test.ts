import { activeTabFromPath, isConversationPath, orgPath, SHELL_TAB_IDS } from "./routes";

describe("shell routes", () => {
    it("builds organization paths per tab", () => {
        expect(orgPath("org_1")).toBe("/orgs/org_1/inbox");
        expect(orgPath("org_1", "inbox")).toBe("/orgs/org_1/inbox");
        expect(orgPath("org_1", "internal")).toBe("/orgs/org_1/internal");
        expect(orgPath("org_1", "bot")).toBe("/orgs/org_1/bot");
        expect(orgPath("org_1", "account")).toBe("/orgs/org_1/account");
        expect(orgPath("a/b", "inbox")).toBe("/orgs/a%2Fb/inbox");
    });

    it("resolves the active tab from the pathname", () => {
        expect(activeTabFromPath("/orgs/org_1/inbox")).toBe("inbox");
        expect(activeTabFromPath("/orgs/org_1/inbox/conv_1")).toBe("inbox");
        expect(activeTabFromPath("/orgs/org_1/internal")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/internal/conv_1")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/internal/line/conv_1")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/internal/line/conv_1/details")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/bot/thread_1")).toBe("bot");
        expect(activeTabFromPath("/orgs/org_1/account")).toBe("account");
        expect(activeTabFromPath("/orgs/org_1")).toBe("inbox");
        expect(SHELL_TAB_IDS).toEqual(["inbox", "internal", "bot", "account"]);
    });

    it.each([
        ["/orgs/org_1/inbox/conv_1", true],
        ["/orgs/org_1/inbox/conv_1/details", true],
        ["/orgs/org_1/inbox", false],
        ["/orgs/org_1/internal/line/conv_1", true],
        ["/orgs/org_1/internal/line/conv_1/details", true],
        ["/orgs/org_1/internal/conv_1", true],
        ["/orgs/org_1/internal/conv_1/details", true],
        ["/orgs/org_1/internal", false],
        ["/orgs/org_1/internal/new", false],
        ["/orgs/org_1/internal/line", false],
        ["/orgs/org_1/bot/thread_1", true],
        ["/orgs/org_1/bot", false],
        ["/orgs/org_1/account", false],
        ["/orgs/org_1", false],
    ])("marks whether %s is a conversation route", (pathname, expected) => {
        expect(isConversationPath(pathname)).toBe(expected);
    });
});
