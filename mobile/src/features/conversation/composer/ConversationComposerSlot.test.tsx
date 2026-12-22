jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock(
    "vitest",
    () => {
        const originals = new Map<string, { present: boolean; value: unknown }>();
        return {
            vi: {
                fn: jest.fn,
                stubGlobal(name: string, value: unknown) {
                    if (!originals.has(name)) {
                        originals.set(name, {
                            present: name in globalThis,
                            value: (globalThis as Record<string, unknown>)[name],
                        });
                    }
                    (globalThis as Record<string, unknown>)[name] = value;
                },
                unstubAllGlobals() {
                    for (const [name, entry] of originals) {
                        if (entry.present) {
                            (globalThis as Record<string, unknown>)[name] = entry.value;
                        } else {
                            delete (globalThis as Record<string, unknown>)[name];
                        }
                    }
                    originals.clear();
                },
            },
        };
    },
    { virtual: true },
);

import "../../../ui/testMocks";
import { useState } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { clearAvatarCache } from "@console/api/avatars";
import { setToken } from "@console/api/client";
import type { ConversationMessage, SentMessage } from "@console/api/conversation";
import type { InboxConversation } from "@console/api/inbox";
import {
    conversationAbilities,
    type ConversationAbilities,
} from "@console/components/inbox/conversationData";
import { resetDrafts } from "@console/components/inbox/useDrafts";
import { apiError, FakeServer, type Call } from "@console/testing/server";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { ConversationComposerSlot } from "./ConversationComposerSlot";

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        ...overrides,
    };
}

function message(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return {
        id: "msg_9",
        org_id: "org_1",
        conversation_id: "conv_1",
        direction: "out",
        role: "assistant",
        origin: "human",
        author_id: "user:usr_b",
        author_name: "B Operator",
        text: "Hello from mobile",
        attachments: null,
        turn_id: "turn_1",
        created_at: 100,
        ...overrides,
    };
}

function sentPayload(
    text: string,
    conversationOverrides: Partial<InboxConversation>,
    overrides: Partial<SentMessage> = {},
): SentMessage {
    return {
        message: message({ text }),
        outbox: {
            id: "outbox_1",
            turn_id: "turn_1",
            kind: "text",
            state: "pending",
            created_at: 100,
        },
        conversation: conversation({ assignee_id: "user:usr_b", version: 2, ...conversationOverrides }),
        transferred: true,
        repeated: false,
        ...overrides,
    };
}

interface HarnessProps {
    initial: InboxConversation;
    abilities?: ConversationAbilities;
    onConversationChange?: (next: InboxConversation) => void;
    onMessageSent?: (sent: ConversationMessage) => void;
    onRefresh?: () => void;
}

function Harness({
    initial,
    abilities,
    onConversationChange,
    onMessageSent,
    onRefresh,
}: HarnessProps) {
    const [current, setCurrent] = useState(initial);
    const resolved =
        abilities ?? conversationAbilities("operator", true, initial.agent_id);
    return (
        <ThemeProvider>
            <I18nProvider>
                <ConversationComposerSlot
                    orgId="org_1"
                    conversationId="conv_1"
                    conversation={current}
                    actorName="B Operator"
                    abilities={resolved}
                    onConversationChange={(next) => {
                        setCurrent(next);
                        onConversationChange?.(next);
                    }}
                    onMessageSent={(sent) => onMessageSent?.(sent)}
                    onRefresh={() => onRefresh?.()}
                />
            </I18nProvider>
        </ThemeProvider>
    );
}

const createObjectURL = jest.fn();
const revokeObjectURL = jest.fn();
let objectUrlSequence = 0;

function baseServer(): FakeServer {
    return new FakeServer().respond("GET", "/admin/v1/orgs/org_1/departments", {
        status: 200,
        body: { items: [{ id: "dep_1", name: "Sales" }] },
    });
}

beforeEach(() => {
    setLocale("en-US");
    resetDrafts();
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:avatar-${++objectUrlSequence}`);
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
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    resetDrafts();
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken(null);
});

describe("ConversationComposerSlot", () => {
    it("sends the text with the conversation version and applies the server result", async () => {
        const posted: Call[] = [];
        baseServer()
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                posted.push(call);
                const body = call.body as { text: string };
                return {
                    status: 201,
                    body: sentPayload(body.text, {
                        status: "transferred",
                        assignee_id: "user:usr_b",
                        version: 4,
                    }),
                };
            })
            .install();
        const onConversationChange = jest.fn();
        const onMessageSent = jest.fn();
        const onRefresh = jest.fn();
        const view = await render(
            <Harness
                initial={conversation({ version: 3 })}
                onConversationChange={onConversationChange}
                onMessageSent={onMessageSent}
                onRefresh={onRefresh}
            />,
        );
        await waitFor(() => expect(screen.getByText("AI ACTIVE")).toBeTruthy());
        expect(screen.getByTestId("conversation-control-body").props.children).toBe(
            "Take over the conversation to reply as a human attendant.",
        );
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send and take over");

        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "  Hello from mobile  ",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));

        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(posted).toHaveLength(1);
        expect(posted[0]?.headers["if-match"]).toBe("3");
        expect(posted[0]?.body).toMatchObject({
            text: "Hello from mobile",
            attachment_ids: [],
        });
        const clientMessageId = (posted[0]?.body as { client_message_id: string })
            .client_message_id;
        expect(clientMessageId).toMatch(/^cmsg_/);
        expect(onMessageSent.mock.calls[0]?.[0]).toMatchObject({
            id: "msg_9",
            text: "Hello from mobile",
        });
        expect(onConversationChange).toHaveBeenCalledTimes(1);
        expect(onConversationChange.mock.calls[0]?.[0]).toMatchObject({
            version: 4,
            assignee_id: "user:usr_b",
        });
        expect(onRefresh).toHaveBeenCalled();
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
        expect(screen.queryByTestId("conversation-composer-optimistic")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-error")).toBeNull();
        expect(screen.getByText("HUMAN MODE")).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send");
        expect(screen.getByText("Replying as B Operator.")).toBeTruthy();
        await view.unmount();
    });

    it("keeps the optimistic bubble on failure and retries with the same client message id", async () => {
        const ids: string[] = [];
        let attempts = 0;
        baseServer()
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                const body = call.body as { text: string; client_message_id: string };
                ids.push(body.client_message_id);
                attempts += 1;
                if (attempts === 1) {
                    return { status: 500, body: { code: "internal", message: "offline" } };
                }
                return { status: 201, body: sentPayload(body.text, { version: 2 }) };
            })
            .install();
        const onMessageSent = jest.fn();
        await render(<Harness initial={conversation()} onMessageSent={onMessageSent} />);
        await productReady();
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Retry hello",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));

        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-error").props.children).toBe(
                "The message was not sent. Try again.",
            ),
        );
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
        expect(screen.getByText("Retry hello")).toBeTruthy();
        const retry = await waitFor(() =>
            screen.getByTestId("conversation-composer-retry-out:1"),
        );
        expect(ids).toHaveLength(1);

        await fireEvent.press(retry);
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(ids).toHaveLength(2);
        expect(ids[0]).toBe(ids[1]);
        expect(onMessageSent.mock.calls[0]?.[0]).toMatchObject({
            text: "Retry hello",
        });
        expect(screen.queryByTestId("conversation-composer-optimistic")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-error")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-retry-out:1")).toBeNull();
    });

    it("shows the conflict banner, keeps the draft and reloads the conversation version", async () => {
        const versions: string[] = [];
        baseServer()
            .respond("GET", "/conversations/conv_1", {
                status: 200,
                body: conversation({ version: 5 }),
            })
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                const body = call.body as { text: string };
                versions.push(call.headers["if-match"] ?? "");
                if (versions.length === 1) {
                    return apiError(412, "version_conflict", "stale version");
                }
                return { status: 201, body: sentPayload(body.text, { version: 6 }) };
            })
            .install();
        const onConversationChange = jest.fn();
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation({ version: 3 })}
                onConversationChange={onConversationChange}
                onMessageSent={onMessageSent}
            />,
        );
        await productReady();
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Conflict draft",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));

        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-conflict")).toBeTruthy(),
        );
        expect(
            screen.getByText("This conversation changed. Reload to continue."),
        ).toBeTruthy();
        expect(screen.getByText("Draft kept")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "Conflict draft",
        );
        expect(screen.queryByTestId("conversation-composer-optimistic")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-error")).toBeNull();

        await fireEvent.press(screen.getByTestId("conversation-composer-reload"));
        await waitFor(() =>
            expect(onConversationChange).toHaveBeenCalledWith(
                expect.objectContaining({ version: 5 }),
            ),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-composer-conflict")).toBeNull(),
        );

        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(versions).toEqual(["3", "5"]);
    });

    it("takes over the conversation and enables the human composer", async () => {
        const taken: Call[] = [];
        baseServer()
            .respond("POST", "/conversations/conv_1/takeover", (call) => {
                taken.push(call);
                return {
                    status: 200,
                    body: conversation({
                        status: "transferred",
                        assignee_id: "user:usr_b",
                        version: 2,
                    }),
                };
            })
            .install();
        const onConversationChange = jest.fn();
        const onRefresh = jest.fn();
        await render(
            <Harness
                initial={conversation({ version: 1 })}
                onConversationChange={onConversationChange}
                onRefresh={onRefresh}
            />,
        );
        await productReady();
        expect(screen.getByText("AI ACTIVE")).toBeTruthy();
        expect(screen.getByText("Send and take over pauses the AI assistant.")).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-input").props.accessibilityState,
        ).toMatchObject({ disabled: false });

        await fireEvent.press(screen.getByTestId("conversation-control-takeover"));
        await waitFor(() => expect(screen.getByText("HUMAN MODE")).toBeTruthy());
        expect(taken).toHaveLength(1);
        expect(onConversationChange).toHaveBeenCalledWith(
            expect.objectContaining({ assignee_id: "user:usr_b", version: 2 }),
        );
        expect(onRefresh).toHaveBeenCalled();
        expect(
            screen.getByTestId("conversation-composer-input").props.accessibilityState,
        ).toMatchObject({ disabled: false });
        expect(screen.getByText("Replying as B Operator.")).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send");
    });

    it("confirms hand back and returns ownership to the assistant", async () => {
        const handed: Call[] = [];
        baseServer()
            .respond("POST", "/conversations/conv_1/handback", (call) => {
                handed.push(call);
                return {
                    status: 200,
                    body: conversation({
                        status: "open",
                        assignee_id: null,
                        version: 3,
                    }),
                };
            })
            .install();
        const onConversationChange = jest.fn();
        const onRefresh = jest.fn();
        await render(
            <Harness
                initial={conversation({
                    status: "transferred",
                    assignee_id: "user:usr_b",
                    version: 2,
                })}
                onConversationChange={onConversationChange}
                onRefresh={onRefresh}
            />,
        );
        await productReady();
        expect(screen.getByText("HUMAN MODE")).toBeTruthy();

        await fireEvent.press(screen.getByTestId("conversation-control-handback"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-handback-sheet")).toBeTruthy(),
        );
        expect(screen.getByText("Hand back to the assistant")).toBeTruthy();
        expect(
            screen.getByText(
                "The AI assistant replies to the next customer messages again.",
            ),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-handback-cancel"));
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-handback-sheet")).toBeNull(),
        );
        expect(handed).toHaveLength(0);

        await fireEvent.press(screen.getByTestId("conversation-control-handback"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-handback-confirm")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-handback-confirm"));
        await waitFor(() => expect(screen.getByText("AI ACTIVE")).toBeTruthy());
        expect(handed).toHaveLength(1);
        expect(screen.queryByTestId("conversation-handback-sheet")).toBeNull();
        expect(onConversationChange).toHaveBeenCalledWith(
            expect.objectContaining({ assignee_id: null, version: 3 }),
        );
        expect(onRefresh).toHaveBeenCalled();
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send and take over");
    });

    it("shows the action error inside the hand back sheet when the server refuses", async () => {
        baseServer()
            .respond(
                "POST",
                "/conversations/conv_1/handback",
                apiError(409, "conversation_without_assistant", "no assistant"),
            )
            .install();
        await render(
            <Harness
                initial={conversation({
                    status: "transferred",
                    assignee_id: "user:usr_b",
                    version: 2,
                })}
            />,
        );
        await productReady();
        await fireEvent.press(screen.getByTestId("conversation-control-handback"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-handback-confirm")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-handback-confirm"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-handback-error").props.children).toBe(
                "This conversation has no assistant to hand back to.",
            ),
        );
        expect(screen.getByTestId("conversation-handback-sheet")).toBeTruthy();
    });

    it("shows the takeover error below the strip", async () => {
        baseServer()
            .respond(
                "POST",
                "/conversations/conv_1/takeover",
                apiError(403, "forbidden", "no permission"),
            )
            .install();
        await render(<Harness initial={conversation()} />);
        await productReady();
        await fireEvent.press(screen.getByTestId("conversation-control-takeover"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-error").props.children).toBe(
                "The action did not complete. Try again.",
            ),
        );
    });

    it("reopens a closed whatsapp conversation by sending and announces it", async () => {
        const posted: Call[] = [];
        baseServer()
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                posted.push(call);
                const body = call.body as { text: string };
                return {
                    status: 201,
                    body: sentPayload(
                        body.text,
                        {
                            status: "open",
                            assignee_id: "user:usr_b",
                            version: 2,
                        },
                        { reopened: true, transferred: false },
                    ),
                };
            })
            .install();
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation({
                    status: "closed",
                    assignee_id: "user:usr_b",
                    version: 1,
                })}
                onMessageSent={onMessageSent}
            />,
        );
        await productReady();
        expect(screen.getByText("CLOSED")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-input").props.placeholder).toBe(
            "Closed conversation — write to reopen it",
        );
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send and reopen");

        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Hello again",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(posted).toHaveLength(1);
        expect(screen.getByTestId("conversation-composer-reopened").props.children).toBe(
            "Conversation reopened and assigned to you.",
        );
    });

    it("keeps the draft per conversation through the shared drafts hook", async () => {
        baseServer().install();
        const first = await render(<Harness initial={conversation()} />);
        await productReady();
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Draft in progress",
        );
        await first.unmount();

        await render(<Harness initial={conversation()} />);
        await productReady();
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "Draft in progress",
        );
    });

    it("passes the assistant avatar version and ring to the control strip", async () => {
        const server = baseServer()
            .respond("GET", "/avatar", {
                status: 200,
                text: "image-bytes",
                headers: { "content-type": "image/png", "cache-control": "private, max-age=60" },
            })
            .install();
        await render(
            <Harness
                initial={conversation({
                    agent_avatar_version: "ver_1",
                    agent_avatar_border_color: "emerald",
                })}
            />,
        );
        await productReady();
        const image = await screen.findByTestId("conversation-control-avatar-image");
        expect(image.props.source).toEqual({ uri: "blob:avatar-1" });
        const calls = server.callsFor("GET", "/agents/agent_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("v=ver_1");
    });

    it("shows the channel owner label and sends without a name header for a personal conversation", async () => {
        setLocale("pt-BR");
        const posted: Call[] = [];
        baseServer()
            .respond("GET", "/members?limit=200", {
                status: 200,
                body: {
                    items: [
                        {
                            actor_ids: ["user:alice"],
                            actors: [
                                { actor_id: "user:alice", display_name: "Alice Prado" },
                            ],
                        },
                    ],
                    next_cursor: null,
                },
            })
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                posted.push(call);
                const body = call.body as { text: string };
                return {
                    status: 201,
                    body: sentPayload(body.text, {
                        status: "open",
                        assignee_id: "user:usr_b",
                        agent_id: null,
                        agent_name: null,
                        channel_owner_actor_id: "user:alice",
                        version: 2,
                    }),
                };
            })
            .install();
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation({
                    agent_id: null,
                    agent_name: null,
                    channel_owner_actor_id: "user:alice",
                    status: "open",
                    assignee_id: null,
                })}
                onMessageSent={onMessageSent}
            />,
        );

        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "WhatsApp de Alice Prado",
            ),
        );

        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "  Hello on my own number  ",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));

        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(posted).toHaveLength(1);
        expect(posted[0]?.url).toContain("/admin/v1/orgs/org_1/conversations/conv_1/messages");
        expect(posted[0]?.body).toMatchObject({ text: "Hello on my own number" });
        expect(
            Object.values(posted[0]?.headers ?? {}).some((value) =>
                String(value).includes("Alice"),
            ),
        ).toBe(false);
    });
});

async function productReady(): Promise<void> {
    await waitFor(() =>
        expect(screen.getByTestId("conversation-control-strip")).toBeTruthy(),
    );
}
