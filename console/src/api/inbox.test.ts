import { describe, expect, it } from "vitest";
import {
    patchConversationAvatar,
    patchConversationAvatars,
    type InboxConversation,
} from "./inbox";

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511000000000",
        client_name: "Ana Paula",
        summary: null,
        target_department_id: null,
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        ...overrides,
    };
}

describe("conversation avatar patches", () => {
    it("updates the contact version in place and keeps the same object when unchanged", () => {
        const original = conversation({ avatar_version: "v1", account_avatar_version: "a1" });
        const updated = patchConversationAvatar(original, "contact", "v2");
        expect(updated.avatar_version).toBe("v2");
        expect(updated.account_avatar_version).toBe("a1");
        expect(updated).not.toBe(original);
        expect(patchConversationAvatar(updated, "contact", "v2")).toBe(updated);
        expect(updated.version).toBe(1);
    });

    it("updates the account version and clears it with null", () => {
        const original = conversation({
            avatar_version: "v1",
            account_avatar_version: "a1",
        });
        const updated = patchConversationAvatar(original, "account", "a2");
        expect(updated.account_avatar_version).toBe("a2");
        expect(updated.avatar_version).toBe("v1");
        const cleared = patchConversationAvatar(updated, "account", null);
        expect(cleared.account_avatar_version).toBeNull();
        expect(cleared.avatar_version).toBe("v1");
        const empty = patchConversationAvatar(updated, "account", "");
        expect(empty.account_avatar_version).toBeNull();
    });

    it("patches only the matching conversation item in the list", () => {
        const items = [
            conversation({ id: "conv_1", avatar_version: "v1" }),
            conversation({ id: "conv_2", avatar_version: "v1" }),
        ];
        const next = patchConversationAvatars(items, "conv_1", "contact", "v9");
        expect(next).not.toBe(items);
        expect(next[0]?.avatar_version).toBe("v9");
        expect(next[1]).toBe(items[1]);
        expect(patchConversationAvatars(next, "conv_1", "contact", "v9")).toBe(next);
        expect(patchConversationAvatars(next, "missing", "contact", null)).toBe(next);
    });
});
