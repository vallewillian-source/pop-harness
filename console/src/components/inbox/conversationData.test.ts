import { describe, expect, it } from "vitest";
import type {
    ConversationAttachment,
    ConversationMessage,
    ConversationTurn,
} from "../../api/conversation";
import {
    AUTO_REOPEN_CHANNELS,
    authorName,
    authorTagKey,
    canReopenBySending,
    conversationAbilities,
    conversationActionErrorKey,
    conversationOwner,
    isAiActive,
    isDevicePaused,
    isVersionConflict,
    mergeMessages,
    messageSide,
    newClientMessageId,
    ownReaction,
    parseAttachments,
    patchMessageReactions,
    reactionErrorKey,
    reactionTotal,
    runningTurn,
    sameEmoji,
    turnIsStreaming,
    unreadDividerIndex,
    withOwnReaction,
} from "./conversationData";

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return {
        id: "msg_1",
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: null,
        text: "hello",
        attachments: null,
        turn_id: null,
        created_at: 1_700_000_000_000,
        ...overrides,
    };
}

function turn(overrides: Partial<ConversationTurn> = {}): ConversationTurn {
    return {
        id: "turn_1",
        org_id: "org_1",
        conversation_id: "conv_1",
        state: "running",
        tools: [],
        error: null,
        started_at: 1_700_000_000_000,
        finished_at: null,
        ...overrides,
    };
}

describe("conversation abilities", () => {
    it("gives the viewer reading and marking as read only", () => {
        expect(conversationAbilities("viewer", false)).toEqual({
            canReply: false,
            canTakeover: false,
            canHandback: false,
            canAssignSelf: false,
            canAssignOthers: false,
            canClose: false,
            canReopen: false,
            canMarkRead: true,
        });
    });

    it("lets the operator self assign and not assign somebody else", () => {
        const abilities = conversationAbilities("operator", true);
        expect(abilities.canReply).toBe(true);
        expect(abilities.canAssignSelf).toBe(true);
        expect(abilities.canAssignOthers).toBe(false);
    });

    it("lets a manager assign another attendant", () => {
        expect(conversationAbilities("manager", true).canAssignOthers).toBe(true);
        expect(conversationAbilities("owner", true).canAssignOthers).toBe(true);
    });

    it("keeps handback off for a conversation without an assistant and on when an agent exists", () => {
        for (const role of ["owner", "manager", "operator"] as const) {
            const withoutAssistant = conversationAbilities(role, true, null);
            expect(withoutAssistant.canHandback).toBe(false);
            expect(withoutAssistant.canReply).toBe(true);
            expect(withoutAssistant.canReopen).toBe(true);
            expect(withoutAssistant.canTakeover).toBe(true);
            expect(conversationAbilities(role, true, "agent_1").canHandback).toBe(true);
        }
        expect(conversationAbilities("viewer", false, null).canHandback).toBe(false);
        expect(conversationAbilities("viewer", false, "agent_1").canHandback).toBe(false);
    });
});

describe("conversation action errors", () => {
    it("maps conversation_without_assistant to its own message and other failures to the generic one", () => {
        expect(
            conversationActionErrorKey({
                status: 409,
                code: "conversation_without_assistant",
            }),
        ).toBe("conversation.errorWithoutAssistant");
        expect(conversationActionErrorKey({ status: 409, code: "conversation_closed" })).toBe(
            "conversation.actionFailed",
        );
        expect(conversationActionErrorKey({ status: 500, code: "store" })).toBe(
            "conversation.actionFailed",
        );
        expect(conversationActionErrorKey(null)).toBe("conversation.actionFailed");
    });
});

describe("reopen by sending", () => {
    it("mirrors the server channel list exactly", () => {
        expect([...AUTO_REOPEN_CHANNELS]).toEqual(["whatsapp", "site", "test"]);
    });

    it("lets owner, manager and operator reopen a closed WhatsApp conversation by sending", () => {
        for (const role of ["owner", "manager", "operator"] as const) {
            const abilities = conversationAbilities(role, true);
            expect(canReopenBySending("closed", "whatsapp", abilities)).toBe(true);
            expect(canReopenBySending("closed", "site", abilities)).toBe(true);
            expect(canReopenBySending("closed", "test", abilities)).toBe(true);
        }
    });

    it("never lets a viewer reopen by sending", () => {
        const abilities = conversationAbilities("viewer", false);
        expect(canReopenBySending("closed", "whatsapp", abilities)).toBe(false);
    });

    it("requires both replying and taking over", () => {
        const writer = conversationAbilities("operator", true);
        expect(
            canReopenBySending("closed", "whatsapp", { ...writer, canReply: false }),
        ).toBe(false);
        expect(
            canReopenBySending("closed", "whatsapp", { ...writer, canTakeover: false }),
        ).toBe(false);
    });

    it("refuses channels outside the list", () => {
        const abilities = conversationAbilities("owner", true);
        for (const channel of ["internal", "assistant", "cli", "adapter", null, undefined]) {
            expect(canReopenBySending("closed", channel, abilities)).toBe(false);
        }
    });

    it("only applies to a closed conversation", () => {
        const abilities = conversationAbilities("owner", true);
        expect(canReopenBySending("open", "whatsapp", abilities)).toBe(false);
        expect(canReopenBySending("transferred", "whatsapp", abilities)).toBe(false);
        expect(canReopenBySending(null, "whatsapp", abilities)).toBe(false);
    });
});

describe("message side", () => {
    it("reads the customer, the agent and the human apart", () => {
        expect(messageSide(message())).toBe("in");
        expect(messageSide(message({ direction: "out", origin: "agent" }))).toBe("agent");
        expect(messageSide(message({ direction: "out", origin: "human" }))).toBe("human");
        expect(messageSide(message({ role: "system" }))).toBe("system");
        expect(authorTagKey("agent")).toBe("conversation.authorAgentTag");
        expect(authorTagKey("human")).toBe("conversation.authorHumanTag");
        expect(authorTagKey("in")).toBe("conversation.authorClientTag");
        expect(authorTagKey("system")).toBe("conversation.authorSystemTag");
    });

    it("falls back to the conversation name when the author has none", () => {
        expect(authorName(message(), "Ana Paula")).toBe("Ana Paula");
        expect(authorName(message({ author_name: "Marina" }), "Ana Paula")).toBe("Marina");
    });

    it("prefers the profile name when the author name is the actor id", () => {
        expect(
            authorName(
                message({ author_id: "user:usr_local_owner", author_name: "usr_local_owner" }),
                "Owner Local",
            ),
        ).toBe("Owner Local");
        expect(
            authorName(
                message({ author_id: "user:usr_local_owner", author_name: "user:usr_local_owner" }),
                "Owner Local",
            ),
        ).toBe("Owner Local");
        expect(
            authorName(
                message({ author_id: "global:usr_local_owner", author_name: "usr_local_owner" }),
                "Owner Local",
            ),
        ).toBe("Owner Local");
    });

    it("keeps the actor id when no profile name is available", () => {
        expect(
            authorName(
                message({ author_id: "user:usr_local_owner", author_name: "usr_local_owner" }),
                "",
            ),
        ).toBe("usr_local_owner");
        expect(
            authorName(
                message({ author_id: "user:usr_local_owner", author_name: "usr_local_owner" }),
                "usr_local_owner",
            ),
        ).toBe("usr_local_owner");
        expect(
            authorName(message({ author_id: null, author_name: "usr_local_owner" }), "Owner Local"),
        ).toBe("usr_local_owner");
    });
});

describe("conversation owner", () => {
    it("marks the queue, the human and the AI", () => {
        expect(conversationOwner("transferred", null)).toBe("queue");
        expect(conversationOwner("transferred", "actor_1")).toBe("human");
        expect(conversationOwner("open", null)).toBe("ai");
        expect(conversationOwner("closed", null)).toBe("closed");
        expect(isAiActive("open", null)).toBe(true);
        expect(isAiActive("open", "actor_1")).toBe(false);
        expect(isAiActive("transferred", null)).toBe(false);
    });
});

describe("device paused state", () => {
    const base = {
        status: "transferred",
        assignee_id: null,
        agent_id: "agent_1",
        last_message: { origin: "device" },
    };

    it("holds only for a transferred, unassigned conversation with an assistant whose last message came from the phone", () => {
        expect(isDevicePaused(base)).toBe(true);
        expect(isDevicePaused({ ...base, assignee_id: "actor_1" })).toBe(false);
        expect(isDevicePaused({ ...base, status: "open" })).toBe(false);
        expect(isDevicePaused({ ...base, status: "closed" })).toBe(false);
        expect(isDevicePaused({ ...base, agent_id: null })).toBe(false);
        expect(isDevicePaused({ ...base, last_message: { origin: "client" } })).toBe(false);
        expect(isDevicePaused({ ...base, last_message: { origin: "agent" } })).toBe(false);
        expect(isDevicePaused({ ...base, last_message: null })).toBe(false);
        expect(isDevicePaused({ ...base, last_message: undefined })).toBe(false);
        expect(isDevicePaused(null)).toBe(false);
        expect(isDevicePaused(undefined)).toBe(false);
    });

    it("reads a device message as a human-side bubble", () => {
        expect(messageSide(message({ direction: "out", origin: "device" }))).toBe("human");
    });
});

describe("attachments", () => {
    it("reads the ids the API stores in the message", () => {
        const parsed = parseAttachments(["att_1", "att_2"]);
        expect(parsed.map((attachment) => attachment.id)).toEqual(["att_1", "att_2"]);
        expect(parsed[0]?.url).toBeNull();
    });

    it("reads objects with a signed url and a name", () => {
        const parsed = parseAttachments([
            {
                id: "att_3",
                name: "exame.pdf",
                url: "https://files.example/exame.pdf",
                mime: "application/pdf",
                size_bytes: 2048,
            },
        ]);
        expect(parsed).toEqual<ConversationAttachment[]>([
            {
                id: "att_3",
                name: "exame.pdf",
                url: "https://files.example/exame.pdf",
                mime: "application/pdf",
                sizeBytes: 2048,
            },
        ]);
    });

    it("reads an object that carries the list and ignores an empty value", () => {
        expect(parseAttachments({ items: ["att_4"] })).toHaveLength(1);
        expect(parseAttachments({ attachments: ["att_5"] })).toHaveLength(1);
        expect(parseAttachments(null)).toEqual([]);
        expect(parseAttachments("")).toEqual([]);
    });
});

describe("timeline", () => {
    it("merges without duplicating and orders by time", () => {
        const first = message({ id: "b", created_at: 2 });
        const second = message({ id: "a", created_at: 1 });
        const merged = mergeMessages([first], [second, first]);
        expect(merged.map((item) => item.id)).toEqual(["a", "b"]);
    });

    it("places the unread divider on the first unread inbound message", () => {
        const messages = [
            message({ id: "1" }),
            message({ id: "2", direction: "out", origin: "agent" }),
            message({ id: "3" }),
            message({ id: "4" }),
        ];
        expect(unreadDividerIndex(messages, null, 2)).toBe(2);
        expect(unreadDividerIndex(messages, null, 1)).toBe(3);
        expect(unreadDividerIndex(messages, null, 0)).toBe(-1);
        expect(unreadDividerIndex(messages, null, 9)).toBe(-1);
        expect(unreadDividerIndex(messages, "2", 0)).toBe(2);
        expect(unreadDividerIndex(messages, "3", 0)).toBe(3);
    });
});

describe("running turn", () => {
    it("only treats the newest running turn as streaming", () => {
        expect(runningTurn([])).toBeNull();
        expect(runningTurn([turn({ state: "done" })])).toBeNull();
        expect(runningTurn([turn({ state: "done" }), turn({ id: "turn_2" })])?.id).toBe(
            "turn_2",
        );
    });

    it("stops streaming once the reply of that turn is stored", () => {
        const running = turn();
        expect(turnIsStreaming(running, [])).toBe(true);
        expect(
            turnIsStreaming(running, [message({ id: "reply", direction: "out", origin: "agent", turn_id: "turn_1" })]),
        ).toBe(false);
        expect(turnIsStreaming(null, [])).toBe(false);
    });
});

describe("version conflict", () => {
    it("recognises the 409 and 412 the API returns for a stale If-Match", () => {
        expect(isVersionConflict({ status: 409 })).toBe(true);
        expect(isVersionConflict({ status: 412 })).toBe(true);
        expect(isVersionConflict({ status: 500 })).toBe(false);
        expect(isVersionConflict(null)).toBe(false);
    });
});

describe("client message id", () => {
    it("creates a key the API accepts", () => {
        const id = newClientMessageId();
        expect(id.startsWith("cmsg_")).toBe(true);
        expect(id.length).toBeLessThan(128);
        expect(newClientMessageId()).not.toBe(id);
    });
});

describe("reaction helpers", () => {
    const account = { kind: "account", operator_name: "Marina Souza" };
    const contact = { kind: "contact", name: "Ana Paula" };

    it("finds the account reaction ignoring the variation selector", () => {
        const groups = [
            { emoji: "👍", count: 2, reactors: [contact, account] },
            { emoji: "❤️", count: 1, reactors: [contact] },
        ];
        expect(ownReaction(groups)).toBe("👍");
        expect(sameEmoji("❤️", "❤")).toBe(true);
        expect(reactionTotal(groups)).toBe(3);
    });

    it("applies the own choice optimistically without duplicating the account", () => {
        const groups = [
            { emoji: "👍", count: 2, reactors: [contact, account] },
            { emoji: "❤️", count: 1, reactors: [contact] },
        ];
        const changed = withOwnReaction(groups, "❤️", account);
        expect(ownReaction(changed)).toBe("❤️");
        expect(changed.find((group) => group.emoji === "👍")?.count).toBe(1);
        expect(changed.find((group) => group.emoji === "❤️")?.count).toBe(2);
        expect(withOwnReaction(changed, null, account)).toEqual([
            { emoji: "👍", count: 1, reactors: [contact] },
            { emoji: "❤️", count: 1, reactors: [contact] },
        ]);
    });

    it("patches in place and refuses a stale revision", () => {
        const current = [message({ reactions: [], reactions_revision: 3, can_react: true })];
        const stale = patchMessageReactions(current, {
            message_id: "msg_1",
            reactions: [{ emoji: "👍", count: 1, reactors: [account] }],
            reactions_revision: 2,
            can_react: true,
        });
        expect(stale).toBe(current);
        const fresh = patchMessageReactions(current, {
            message_id: "msg_1",
            reactions: [{ emoji: "👍", count: 1, reactors: [account] }],
            reactions_revision: 4,
            can_react: false,
        });
        expect(fresh[0]?.reactions_revision).toBe(4);
        expect(fresh[0]?.can_react).toBe(false);
        expect(fresh[0]?.text).toBe("hello");
    });

    it("maps every send failure to plain language", () => {
        expect(reactionErrorKey({ status: 400, code: "invalid_emoji" })).toBe(
            "conversation.reactions.errorInvalid",
        );
        expect(reactionErrorKey({ status: 403, code: "forbidden" })).toBe(
            "conversation.reactions.errorReadOnly",
        );
        expect(reactionErrorKey({ status: 404, code: "not_found" })).toBe(
            "conversation.reactions.errorNotVisible",
        );
        expect(reactionErrorKey({ status: 409, code: "conversation_closed" })).toBe(
            "conversation.reactions.errorClosed",
        );
        expect(reactionErrorKey({ status: 409, code: "reaction_unavailable" })).toBe(
            "conversation.reactions.errorUnavailable",
        );
        expect(reactionErrorKey({ status: 409, code: "channel_disconnected" })).toBe(
            "conversation.reactions.errorDisconnected",
        );
        expect(reactionErrorKey({ status: 502, code: "channel_send_failed" })).toBe(
            "conversation.reactions.errorChannel",
        );
        expect(reactionErrorKey({ status: 504, code: "channel_outcome_unknown" })).toBe(
            "conversation.reactions.errorUnknown",
        );
        expect(reactionErrorKey(new Error("boom"))).toBe(
            "conversation.reactions.errorGeneric",
        );
    });
});

describe("attachment media contract fields", () => {
    it("keeps the new media, extraction and transcription fields", () => {
        const parsed = parseAttachments([
            {
                id: "att_media",
                name: "voice.ogg",
                mime: "audio/ogg",
                size_bytes: 1234,
                url: null,
                media_state: "ready",
                media_reason: "download_failed",
                kind: "audio",
                voice: true,
                forwarded: false,
                dangerous: false,
                duration_ms: 42000,
                extraction_status: "skipped",
                extraction_reason: "unsupported",
                extraction_truncated: true,
                transcription_status: "ok",
                transcription_text: "Spoken words",
                transcription_language: "pt",
                transcription_model: "whisper",
                transcription_cost_micros: 10,
            },
        ]);
        expect(parsed[0]).toMatchObject({
            id: "att_media",
            mediaState: "ready",
            mediaReason: "download_failed",
            kind: "audio",
            voice: true,
            forwarded: false,
            dangerous: false,
            durationMs: 42000,
            extractionStatus: "skipped",
            extractionReason: "unsupported",
            extractionTruncated: true,
            transcriptionStatus: "ok",
            transcriptionText: "Spoken words",
            transcriptionLanguage: "pt",
            transcriptionModel: "whisper",
            transcriptionCostMicros: 10,
        });
    });

    it("reads camelCase fields from in-memory objects too", () => {
        const parsed = parseAttachments([
            {
                id: "att_camel",
                name: "note.ogg",
                mediaState: "pending",
                kind: "audio",
                durationMs: 1000,
                transcriptionStatus: "pending",
            },
        ]);
        expect(parsed[0]).toMatchObject({
            mediaState: "pending",
            kind: "audio",
            durationMs: 1000,
            transcriptionStatus: "pending",
        });
    });
});
