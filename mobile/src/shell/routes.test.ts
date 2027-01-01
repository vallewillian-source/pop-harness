import {
    activeTabFromPath,
    contactDetailsPath,
    contactsPath,
    conversationPath,
    internalConversationPath,
    internalNewConversationPath,
    isContactDetailPath,
    isConversationPath,
    orgPath,
    SHELL_TAB_IDS,
} from "./routes";

describe("shell routes", () => {
    it("builds organization paths per tab", () => {
        expect(orgPath("org_1")).toBe("/orgs/org_1/inbox");
        expect(orgPath("org_1", "inbox")).toBe("/orgs/org_1/inbox");
        expect(orgPath("org_1", "internal")).toBe("/orgs/org_1/internal");
        expect(orgPath("org_1", "contacts")).toBe("/orgs/org_1/contacts");
        expect(orgPath("org_1", "bot")).toBe("/orgs/org_1/bot");
        expect(orgPath("org_1", "account")).toBe("/orgs/org_1/account");
        expect(orgPath("a/b", "inbox")).toBe("/orgs/a%2Fb/inbox");
        expect(contactsPath("org_1")).toBe("/orgs/org_1/contacts");
        expect(contactDetailsPath("org_1", "ct_1")).toBe("/orgs/org_1/contacts/ct_1");
        expect(contactDetailsPath("a/b", "c/d")).toBe("/orgs/a%2Fb/contacts/c%2Fd");
    });

    it("builds company, personal and internal conversation paths", () => {
        expect(conversationPath("org_1", "cv_1", false)).toBe("/orgs/org_1/inbox/cv_1");
        expect(conversationPath("org_1", "cv_1", true)).toBe(
            "/orgs/org_1/internal/line/cv_1",
        );
        expect(conversationPath("org 1", "cv/1", true)).toBe(
            "/orgs/org%201/internal/line/cv%2F1",
        );
        expect(internalConversationPath("org_1", "cv_1")).toBe(
            "/orgs/org_1/internal/cv_1",
        );
        expect(internalNewConversationPath("org_1")).toBe("/orgs/org_1/internal/new");
        expect(internalNewConversationPath("org_1", "group")).toBe(
            "/orgs/org_1/internal/new?type=group",
        );
    });

    it("resolves the active tab from the pathname", () => {
        expect(activeTabFromPath("/orgs/org_1/inbox")).toBe("inbox");
        expect(activeTabFromPath("/orgs/org_1/inbox/conv_1")).toBe("inbox");
        expect(activeTabFromPath("/orgs/org_1/internal")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/internal/conv_1")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/internal/line/conv_1")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/internal/line/conv_1/details")).toBe("internal");
        expect(activeTabFromPath("/orgs/org_1/contacts")).toBe("contacts");
        expect(activeTabFromPath("/orgs/org_1/contacts/ct_1")).toBe("contacts");
        expect(activeTabFromPath("/orgs/org_1/bot/thread_1")).toBe("bot");
        expect(activeTabFromPath("/orgs/org_1/account")).toBe("account");
        expect(activeTabFromPath("/orgs/org_1")).toBe("inbox");
        expect(SHELL_TAB_IDS).toEqual(["inbox", "internal", "contacts", "bot", "account"]);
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
        ["/orgs/org_1/contacts", false],
        ["/orgs/org_1/contacts/ct_1", false],
        ["/orgs/org_1", false],
    ])("marks whether %s is a conversation route", (pathname, expected) => {
        expect(isConversationPath(pathname)).toBe(expected);
    });

    it.each([
        ["/orgs/org_1/contacts", false],
        ["/orgs/org_1/contacts/", false],
        ["/orgs/org_1/contacts/ct_1", true],
        ["/orgs/org_1/contacts/ct_1?tab=about", true],
        ["/orgs/org_1/inbox/conv_1", false],
        ["/orgs/org_1", false],
    ])("marks whether %s is a contact details route", (pathname, expected) => {
        expect(isContactDetailPath(pathname)).toBe(expected);
    });
});
