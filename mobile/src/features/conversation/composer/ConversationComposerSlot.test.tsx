jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-document-picker", () => ({
    getDocumentAsync: jest.fn(),
}));
const mockUploadConversationAttachment = jest.fn();
jest.mock("../../messaging/attachmentUpload", () => ({
    uploadConversationAttachment: (...args: unknown[]) =>
        mockUploadConversationAttachment(...args),
    uploadInternalAttachment: jest.fn(),
}));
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

import "../../../markdown/testEsm";
import "../../../ui/testMocks";
import { useState } from "react";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react-native";
import * as DocumentPicker from "expo-document-picker";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { clearAvatarCache } from "@console/api/avatars";
import { setToken } from "@console/api/client";
import { ConversationFileError } from "@console/api/conversationFiles";
import type { ConversationMessage, SentMessage } from "@console/api/conversation";
import type { InboxConversation } from "@console/api/inbox";
import { configurePlatform, platform } from "@console/platform";
import {
    conversationAbilities,
    type ConversationAbilities,
} from "@console/components/inbox/conversationData";
import type { ReplyTarget } from "@console/replies/types";
import { Button } from "../../../ui";
import { resetComposerDrafts } from "./composerState";
import { apiError, FakeServer, type Call } from "@console/testing/server";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { flattenedStyle } from "../../../ui/testStyles";
import { ConversationControlStrip, useConversationControl } from "../control";
import { ConversationTimeline } from "../timeline";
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
    initialMessages?: ConversationMessage[];
    abilities?: ConversationAbilities;
    onConversationChange?: (next: InboxConversation) => void;
    onMessageSent?: (sent: ConversationMessage) => void;
    onRefresh?: () => void;
}

function Harness({
    initial,
    initialMessages = [],
    abilities,
    onConversationChange,
    onMessageSent,
    onRefresh,
}: HarnessProps) {
    const [current, setCurrent] = useState(initial);
    const [messages, setMessages] = useState<ConversationMessage[]>(initialMessages);
    const resolved =
        abilities ?? conversationAbilities("operator", true, initial.agent_id);
    const control = useConversationControl({
        orgId: "org_1",
        conversationId: "conv_1",
        conversation: current,
        actorName: "B Operator",
        abilities: resolved,
        onConversationChange: (next) => {
            setCurrent(next);
            onConversationChange?.(next);
        },
        onMessageSent: (sent) => {
            setMessages((previous) => [
                ...previous.filter((item) => item.id !== sent.id),
                sent,
            ]);
            onMessageSent?.(sent);
        },
        onRefresh: () => onRefresh?.(),
    });
    return (
        <ThemeProvider>
            <I18nProvider>
                <ConversationControlStrip control={control} />
                <ConversationTimeline
                    orgId="org_1"
                    conversationId="conv_1"
                    messages={messages}
                    loading={false}
                    error={null}
                    onRetry={jest.fn()}
                    hasMore={false}
                    loadingMore={false}
                    onLoadMore={jest.fn()}
                    unread={0}
                    unreadMarker={null}
                    viewerId={null}
                    channel={current.channel}
                    agentAvatar={{
                        agentId: current.agent_id,
                        avatarVersion: current.agent_avatar_version ?? null,
                        borderColor: current.agent_avatar_border_color ?? null,
                    }}
                    streaming={null}
                    names={{ client: "Ana Paula", agent: "Bia", actor: "B Operator" }}
                    optimistic={control.optimistic}
                    onRetryOptimistic={control.retry}
                    onReply={(target) => control.setReplyTarget(target)}
                />
                <ConversationComposerSlot control={control} />
            </I18nProvider>
        </ThemeProvider>
    );
}

const createObjectURL = jest.fn();
const revokeObjectURL = jest.fn();
let objectUrlSequence = 0;
const mockGetDocumentAsync = DocumentPicker.getDocumentAsync as jest.Mock;

function baseServer(): FakeServer {
    return new FakeServer().respond("GET", "/admin/v1/orgs/org_1/departments", {
        status: 200,
        body: { items: [{ id: "dep_1", name: "Sales" }] },
    });
}

beforeEach(() => {
    setLocale("en-US");
    resetComposerDrafts();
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
    mockGetDocumentAsync.mockReset();
    mockUploadConversationAttachment.mockReset();
});

afterEach(() => {
    resetComposerDrafts();
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken(null);
});

describe("useConversationControl with the strip and the message bar", () => {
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "Bia is leading the conversation",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send and take over");
        await fireEvent(screen.getByTestId("conversation-composer-input"), "focus");
        expect(screen.getByText("Send and take over pauses the AI assistant.")).toBeTruthy();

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
        expect(screen.queryByText("Sending…")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-error")).toBeNull();
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "You took over this conversation",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send");
        await fireEvent(screen.getByTestId("conversation-composer-input"), "focus");
        expect(screen.getByTestId("conversation-composer-context")).toBeTruthy();
        expect(screen.getAllByText("Hello from mobile")).toHaveLength(1);
        await view.unmount();
    });

    it("moves the in-flight message to the end of the conversation without duplicating the real one", async () => {
        baseServer()
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                const body = call.body as { text: string };
                return {
                    status: 201,
                    body: sentPayload(body.text, { version: 2 }),
                };
            })
            .install();
        const baseFetch = globalThis.fetch;
        let release: (() => void) | null = null;
        globalThis.fetch = jest.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
            const url =
                typeof input === "string"
                    ? input
                    : input instanceof URL
                      ? input.toString()
                      : input.url;
            if (url.includes("/conversations/conv_1/messages") && init?.method === "POST") {
                await new Promise<void>((resolve) => {
                    release = resolve;
                });
            }
            return baseFetch(input, init);
        }) as unknown as typeof fetch;
        const onMessageSent = jest.fn();
        await render(<Harness initial={conversation()} onMessageSent={onMessageSent} />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title")).toBeTruthy(),
        );
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "In flight hello",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));

        await waitFor(() => expect(screen.getByText("In flight hello")).toBeTruthy());
        expect(screen.getByTestId("conversation-composer-optimistic-out:1")).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-optimistic-status-out:1").props
                .children,
        ).toBe("Sending…");
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
        await waitFor(() => expect(release).not.toBeNull());
        await act(async () => {
            release?.();
        });
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(
            screen.queryByTestId("conversation-composer-optimistic-out:1"),
        ).toBeNull();
        expect(screen.getAllByText("In flight hello")).toHaveLength(1);
    });

    it("keeps the failed message with retry and resends with the same client message id", async () => {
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title")).toBeTruthy(),
        );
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
        expect(screen.getByTestId("conversation-composer-optimistic-out:1")).toBeTruthy();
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
        expect(screen.queryByTestId("conversation-composer-optimistic-out:1")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-error")).toBeNull();
        expect(screen.queryByTestId("conversation-composer-retry-out:1")).toBeNull();
    });

    it("shows the conflict notice, keeps the draft and reloads the conversation version", async () => {
        const versions: string[] = [];
        baseServer()
            .respond("GET", "/conversations/conv_1", {
                status: 200,
                body: conversation({ version: 5, target_department_id: "dep_1" }),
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title")).toBeTruthy(),
        );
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
        expect(screen.queryByTestId("conversation-composer-optimistic-out:1")).toBeNull();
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

    it("takes over the conversation once and enables the human message bar", async () => {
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "Bia is leading the conversation",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send and take over");
        await fireEvent(screen.getByTestId("conversation-composer-input"), "focus");
        expect(screen.getByText("Send and take over pauses the AI assistant.")).toBeTruthy();

        await fireEvent.press(screen.getByTestId("conversation-control-takeover"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "You took over this conversation",
            ),
        );
        expect(taken).toHaveLength(1);
        expect(onConversationChange).toHaveBeenCalledWith(
            expect.objectContaining({ assignee_id: "user:usr_b", version: 2 }),
        );
        expect(onRefresh).toHaveBeenCalled();
        await fireEvent(screen.getByTestId("conversation-composer-input"), "focus");
        expect(screen.getByTestId("conversation-composer-context")).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-send").props.accessibilityLabel,
        ).toBe("Send");
    });

    it("takes over once from the strip action and from the modal action", async () => {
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
        const first = await render(<Harness initial={conversation()} />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-takeover")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-control-takeover"));
        await waitFor(() => expect(taken).toHaveLength(1));
        await first.unmount();

        resetComposerDrafts();
        taken.length = 0;
        await render(<Harness initial={conversation()} />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-open")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-control-open"));
        await screen.findByTestId("conversation-control-sheet");
        await fireEvent.press(screen.getByTestId("conversation-control-sheet-action"));
        await waitFor(() => expect(taken).toHaveLength(1));
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-control-sheet")).toBeNull(),
        );
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "You took over this conversation",
        );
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "You took over this conversation",
            ),
        );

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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "Bia is leading the conversation",
            ),
        );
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

    it("closes the control modal before opening the handback confirmation and calls handback once", async () => {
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
        await render(
            <Harness
                initial={conversation({
                    status: "transferred",
                    assignee_id: "user:usr_b",
                    version: 2,
                })}
            />,
        );
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-open")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-control-open"));
        await screen.findByTestId("conversation-control-sheet");
        expect(
            within(screen.getByTestId("conversation-control-badge")).getByText(
                "HUMAN MODE",
            ),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-control-sheet-action"));
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-control-sheet")).toBeNull(),
        );
        await screen.findByTestId("conversation-handback-sheet");
        await fireEvent.press(screen.getByTestId("conversation-handback-confirm"));
        await waitFor(() => expect(handed).toHaveLength(1));
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-handback-sheet")).toBeNull(),
        );
        expect(handed).toHaveLength(1);
    });

    it("shows the handback error inside the sheet when the server refuses", async () => {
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-handback")).toBeTruthy(),
        );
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

    it("replaces the strip text with the failure and opens the detail in the modal", async () => {
        baseServer()
            .respond(
                "POST",
                "/conversations/conv_1/takeover",
                apiError(409, "version_conflict", "stale version"),
            )
            .install();
        await render(<Harness initial={conversation()} />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-takeover")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-control-takeover"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-error").props.children).toBe(
                "The action did not complete. Try again.",
            ),
        );
        expect(screen.queryByTestId("conversation-control-title")).toBeNull();
        await fireEvent.press(screen.getByTestId("conversation-control-open"));
        await screen.findByTestId("conversation-control-sheet");
        expect(screen.getByTestId("conversation-control-sheet-error").props.children).toBe(
            "The action did not complete. Try again.",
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                "Conversation closed",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-input").props.placeholder,
        ).toBe("Closed conversation — write to reopen it");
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
        expect(screen.getByText("Conversation reopened and assigned to you.")).toBeTruthy();
    });

    it("keeps the closed notice without a field when reopening is not allowed", async () => {
        baseServer().install();
        await render(
            <Harness
                initial={conversation({
                    status: "closed",
                    channel: "matrix",
                    assignee_id: "user:usr_b",
                })}
            />,
        );
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-readonly")).toBeTruthy(),
        );
        expect(
            screen.getByText("This conversation is closed. Reopen it to reply."),
        ).toBeTruthy();
        expect(screen.queryByTestId("conversation-composer-input")).toBeNull();
    });

    it("keeps the draft per conversation through the shared drafts hook", async () => {
        baseServer().install();
        const first = await render(<Harness initial={conversation()} />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-input")).toBeTruthy(),
        );
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Draft in progress",
        );
        await first.unmount();

        await render(<Harness initial={conversation()} />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
                "Draft in progress",
            ),
        );
    });

    it("passes the assistant avatar version and ring to the control sheet", async () => {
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
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-open")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("conversation-control-open"));
        await screen.findByTestId("conversation-control-sheet");
        const image = await screen.findByTestId("conversation-control-avatar-image");
        expect(image.props.source).toEqual({ uri: "blob:avatar-1" });
        const calls = server.callsFor("GET", "/agents/agent_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("v=ver_1");
    });

    it("shows the personal WhatsApp label without hand back and sends without a name header", async () => {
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
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        expect(screen.queryByTestId("conversation-control-takeover")).toBeTruthy();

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

describe("ConversationComposerSlot", () => {
    it("adds the route bottom safe area padding below the message bar", async () => {
        baseServer().install();
        function Layout() {
            const [current] = useState(conversation());
            const control = useConversationControl({
                orgId: "org_1",
                conversationId: "conv_1",
                conversation: current,
                actorName: "B Operator",
                abilities: conversationAbilities("operator", true, current.agent_id),
                onConversationChange: jest.fn(),
                onMessageSent: jest.fn(),
                onRefresh: jest.fn(),
            });
            return (
                <ThemeProvider>
                    <I18nProvider>
                        <SafeAreaInsetsContext.Provider
                            value={{ top: 0, left: 0, right: 0, bottom: 24 }}
                        >
                            <ConversationComposerSlot control={control} />
                        </SafeAreaInsetsContext.Provider>
                    </I18nProvider>
                </ThemeProvider>
            );
        }
        await render(<Layout />);
        const slot = screen.getByTestId("conversation-composer-slot");
        expect(flattenedStyle(slot.props.style).paddingBottom).toBe(24);
        expect(flattenedStyle(slot.props.style).backgroundColor).toBe("#151719");
    });

    it("uploads through the control, applies the server result and keeps the draft in background", async () => {
        const defaults = platform();
        const listeners = new Set<() => void>();
        configurePlatform({
            appFocus: {
                subscribe: (listener) => {
                    listeners.add(listener);
                    return () => {
                        listeners.delete(listener);
                    };
                },
                isVisible: () => true,
            },
        });
        try {
            baseServer().install();
            mockGetDocumentAsync.mockResolvedValue({
                canceled: false,
                assets: [
                    {
                        name: "bg.pdf",
                        size: 2048,
                        mimeType: "application/pdf",
                        uri: "content://documents/bg.pdf",
                        lastModified: 1,
                    },
                ],
            });
            mockUploadConversationAttachment.mockResolvedValue(
                sentPayload("", { assignee_id: "user:usr_b", version: 4 }),
            );
            const onConversationChange = jest.fn();
            const onMessageSent = jest.fn();
            const onRefresh = jest.fn();
            await render(
                <Harness
                    initial={conversation({ version: 3 })}
                    onConversationChange={onConversationChange}
                    onMessageSent={onMessageSent}
                    onRefresh={onRefresh}
                />,
            );
            await waitFor(() =>
                expect(screen.getByTestId("conversation-control-title")).toBeTruthy(),
            );
            await fireEvent.changeText(
                screen.getByTestId("conversation-composer-input"),
                "Survives background",
            );
            await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
            await waitFor(() => expect(screen.getByText("bg.pdf")).toBeTruthy());
            await act(async () => {
                for (const listener of listeners) listener();
            });
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
                "Survives background",
            );
            expect(screen.getByText("bg.pdf")).toBeTruthy();

            await fireEvent.press(screen.getByTestId("conversation-composer-send"));
            await waitFor(() => expect(mockUploadConversationAttachment).toHaveBeenCalledTimes(1));
            expect(mockUploadConversationAttachment).toHaveBeenCalledWith(
                expect.objectContaining({
                    orgId: "org_1",
                    conversationId: "conv_1",
                    file: expect.objectContaining({ name: "bg.pdf" }),
                    clientMessageId: expect.stringMatching(/^cmsg_/),
                    caption: "Survives background",
                    ifMatch: 3,
                }),
            );
            await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
            expect(onConversationChange).toHaveBeenCalledWith(
                expect.objectContaining({ version: 4, assignee_id: "user:usr_b" }),
            );
            expect(onRefresh).toHaveBeenCalled();
            await waitFor(() => expect(screen.queryByText("bg.pdf")).toBeNull());
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
        } finally {
            configurePlatform(defaults);
        }
    });

    it("retries a failed upload with the same client message id without duplicating", async () => {
        baseServer().install();
        mockGetDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "retry.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/retry.pdf",
                    lastModified: 1,
                },
            ],
        });
        let attempts = 0;
        mockUploadConversationAttachment.mockImplementation(async () => {
            attempts += 1;
            if (attempts === 1) {
                throw new ConversationFileError(0, "network", "offline");
            }
            return sentPayload("", { version: 2 });
        });
        const onMessageSent = jest.fn();
        await render(
            <Harness initial={conversation({ version: 1 })} onMessageSent={onMessageSent} />,
        );
        await waitFor(() =>
            expect(screen.getByTestId("conversation-control-title")).toBeTruthy(),
        );
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Retry caption",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("retry.pdf")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(mockUploadConversationAttachment).toHaveBeenCalledTimes(1));
        expect(await screen.findByText("Could not send retry.pdf.")).toBeTruthy();
        const firstCall = mockUploadConversationAttachment.mock.calls[0]?.[0] as {
            clientMessageId: string;
        };
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "Retry caption",
        );
        await fireEvent.press(screen.getByTestId(/^conversation-composer-tray-retry-/));
        await waitFor(() => expect(mockUploadConversationAttachment).toHaveBeenCalledTimes(2));
        const secondCall = mockUploadConversationAttachment.mock.calls[1]?.[0] as {
            clientMessageId: string;
        };
        expect(secondCall.clientMessageId).toBe(firstCall.clientMessageId);
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        await waitFor(() => expect(screen.queryByText("retry.pdf")).toBeNull());
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
    });
});

function touchEvent(pageX: number, pageY: number) {
    const point = {
        pageX,
        pageY,
        identifier: 1,
        target: 1,
        timestamp: 1,
        locationX: pageX,
        locationY: pageY,
    };
    return {
        nativeEvent: { pageX, pageY, touches: [point], changedTouches: [point] },
    } as never;
}

async function swipeReply(messageId: string) {
    const swipe = screen.getByTestId(`conversation-message-swipe-${messageId}`);
    await act(async () => {
        swipe.props.onStartShouldSetResponderCapture(touchEvent(100, 400));
        expect(swipe.props.onMoveShouldSetResponder(touchEvent(113, 400))).toBe(true);
        swipe.props.onResponderGrant();
        swipe.props.onResponderMove(touchEvent(168, 400));
        swipe.props.onResponderRelease();
    });
}

function replyableMessage(overrides: Partial<ConversationMessage> = {}): ConversationMessage {
    return message({
        id: "msg_question",
        direction: "in",
        role: "user",
        origin: "human",
        author_id: null,
        author_name: "Ana Paula",
        text: "Question?",
        can_reply: true,
        created_at: 100,
        ...overrides,
    } as Partial<ConversationMessage>);
}

function replyTarget(messageId: string, text: string): ReplyTarget {
    return {
        message_id: messageId,
        author: { kind: "contact", id: null, name: "Ana Paula", participant_number: null },
        kind: "text",
        text,
        duration_ms: null,
        file_name: null,
        protected: false,
        thumbnail: null,
    };
}

describe("ConversationControl reply sending", () => {
    it("sends text with reply_to_message_id, focuses the field and shows the banner", async () => {
        const posted: Call[] = [];
        baseServer()
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                posted.push(call);
                const body = call.body as { text: string };
                return { status: 201, body: sentPayload(body.text, { version: 2 }) };
            })
            .install();
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation()}
                initialMessages={[replyableMessage()]}
                onMessageSent={onMessageSent}
            />,
        );
        await waitFor(() => expect(screen.getByText("Question?")).toBeTruthy());
        expect(screen.queryByTestId("conversation-composer-reply-banner")).toBeNull();
        await swipeReply("msg_question");
        const banner = screen.getByTestId("conversation-composer-reply-banner");
        expect(banner).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-reply-banner-quote")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-context")).toBeTruthy();
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Answer with quote",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(posted).toHaveLength(1);
        expect(posted[0]?.body).toMatchObject({
            text: "Answer with quote",
            reply_to_message_id: "msg_question",
        });
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-composer-reply-banner")).toBeNull(),
        );
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe("");
    });

    it("keeps the quote on the optimistic bubble and on retry after a failure", async () => {
        const bodies: Array<{ text: string; reply_to_message_id?: string; client_message_id: string }> = [];
        let attempts = 0;
        baseServer()
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                const body = call.body as {
                    text: string;
                    reply_to_message_id?: string;
                    client_message_id: string;
                };
                bodies.push(body);
                attempts += 1;
                if (attempts === 1) {
                    return { status: 500, body: { code: "internal", message: "offline" } };
                }
                return { status: 201, body: sentPayload(body.text, { version: 2 }) };
            })
            .install();
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation()}
                initialMessages={[replyableMessage()]}
                onMessageSent={onMessageSent}
            />,
        );
        await waitFor(() => expect(screen.getByText("Question?")).toBeTruthy());
        await swipeReply("msg_question");
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Retry with quote",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-error").props.children).toBe(
                "The message was not sent. Try again.",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-optimistic-quote-out:1"),
        ).toBeTruthy();
        expect(
            screen.getByTestId("conversation-composer-optimistic-quote-out:1-line").props
                .children,
        ).toBeTruthy();
        const retry = await waitFor(() =>
            screen.getByTestId("conversation-composer-retry-out:1"),
        );
        await fireEvent.press(retry);
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(bodies).toHaveLength(2);
        expect(bodies[0]).toMatchObject({
            text: "Retry with quote",
            reply_to_message_id: "msg_question",
        });
        expect(bodies[1]).toMatchObject({
            text: "Retry with quote",
            reply_to_message_id: "msg_question",
        });
        expect(bodies[0]?.client_message_id).toBe(bodies[1]?.client_message_id);
        expect(
            screen.queryByTestId("conversation-composer-optimistic-quote-out:1"),
        ).toBeNull();
    });

    it("restores the draft and the quote after a version conflict", async () => {
        const bodies: Array<{ reply_to_message_id?: string }> = [];
        let versionConflict = true;
        baseServer()
            .respond("GET", "/conversations/conv_1", {
                status: 200,
                body: conversation({ version: 5 }),
            })
            .respond("POST", "/conversations/conv_1/messages", (call) => {
                const body = call.body as { text: string; reply_to_message_id?: string };
                bodies.push(body);
                if (versionConflict) {
                    versionConflict = false;
                    return apiError(412, "version_conflict", "stale version");
                }
                return { status: 201, body: sentPayload(body.text, { version: 6 }) };
            })
            .install();
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation({ version: 3 })}
                initialMessages={[replyableMessage()]}
                onMessageSent={onMessageSent}
            />,
        );
        await waitFor(() => expect(screen.getByText("Question?")).toBeTruthy());
        await swipeReply("msg_question");
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Conflict quote",
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-conflict")).toBeTruthy(),
        );
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "Conflict quote",
        );
        expect(screen.getByTestId("conversation-composer-reply-banner")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-composer-reload"));
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-composer-conflict")).toBeNull(),
        );
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(1));
        expect(bodies).toHaveLength(2);
        expect(bodies[1]).toMatchObject({ reply_to_message_id: "msg_question" });
    });

    it("quotes only the first of several uploaded files", async () => {
        const uploads: Array<{ name?: string; replyToMessageId?: string | null }> = [];
        baseServer().install();
        mockGetDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "first.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/first.pdf",
                    lastModified: 1,
                },
                {
                    name: "second.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/second.pdf",
                    lastModified: 2,
                },
            ],
        });
        mockUploadConversationAttachment.mockImplementation(
            async (request: { file: { name: string }; replyToMessageId?: string | null }) => {
                uploads.push({
                    name: request.file.name,
                    replyToMessageId: request.replyToMessageId ?? null,
                });
                return sentPayload("", { version: 3 });
            },
        );
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation()}
                initialMessages={[replyableMessage()]}
                onMessageSent={onMessageSent}
            />,
        );
        await waitFor(() => expect(screen.getByText("Question?")).toBeTruthy());
        await swipeReply("msg_question");
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("first.pdf")).toBeTruthy());
        await waitFor(() => expect(screen.getByText("second.pdf")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(2));
        expect(uploads).toEqual([
            { name: "first.pdf", replyToMessageId: "msg_question" },
            { name: "second.pdf", replyToMessageId: null },
        ]);
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-composer-reply-banner")).toBeNull(),
        );
    });

    it("keeps the quote with the first file when its upload is retried", async () => {
        const uploads: Array<{ name?: string; replyToMessageId?: string | null }> = [];
        baseServer().install();
        mockGetDocumentAsync.mockResolvedValue({
            canceled: false,
            assets: [
                {
                    name: "first.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/first.pdf",
                    lastModified: 1,
                },
                {
                    name: "second.pdf",
                    size: 1024,
                    mimeType: "application/pdf",
                    uri: "content://documents/second.pdf",
                    lastModified: 2,
                },
            ],
        });
        let firstAttempts = 0;
        mockUploadConversationAttachment.mockImplementation(
            async (request: { file: { name: string }; replyToMessageId?: string | null }) => {
                uploads.push({
                    name: request.file.name,
                    replyToMessageId: request.replyToMessageId ?? null,
                });
                if (request.file.name === "first.pdf" && firstAttempts === 0) {
                    firstAttempts += 1;
                    throw new ConversationFileError(0, "network", "offline");
                }
                return sentPayload("", { version: 3 });
            },
        );
        const onMessageSent = jest.fn();
        await render(
            <Harness
                initial={conversation()}
                initialMessages={[replyableMessage()]}
                onMessageSent={onMessageSent}
            />,
        );
        await waitFor(() => expect(screen.getByText("Question?")).toBeTruthy());
        await swipeReply("msg_question");
        await fireEvent.press(screen.getByTestId("conversation-composer-attach"));
        await waitFor(() => expect(screen.getByText("first.pdf")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("conversation-composer-send"));
        expect(await screen.findByText("Could not send first.pdf.")).toBeTruthy();
        expect(uploads).toEqual([
            { name: "first.pdf", replyToMessageId: "msg_question" },
        ]);
        await fireEvent.press(screen.getByTestId(/^conversation-composer-tray-retry-/));
        await waitFor(() => expect(onMessageSent).toHaveBeenCalledTimes(2));
        expect(uploads).toEqual([
            { name: "first.pdf", replyToMessageId: "msg_question" },
            { name: "first.pdf", replyToMessageId: "msg_question" },
            { name: "second.pdf", replyToMessageId: null },
        ]);
    });
});

function DraftHarness({ conversationId }: { conversationId: string }) {
    const [current] = useState(conversation());
    const control = useConversationControl({
        orgId: "org_1",
        conversationId,
        conversation: current,
        actorName: "B Operator",
        abilities: conversationAbilities("operator", true, current.agent_id),
        onConversationChange: jest.fn(),
        onMessageSent: jest.fn(),
        onRefresh: jest.fn(),
    });
    return (
        <ThemeProvider>
            <I18nProvider>
                <Button
                    testID="probe-reply-a"
                    onPress={() => control.setReplyTarget(replyTarget("msg_a", "Quoted A"))}
                >
                    a
                </Button>
                <Button
                    testID="probe-reply-b"
                    onPress={() => control.setReplyTarget(replyTarget("msg_b", "Quoted B"))}
                >
                    b
                </Button>
                <ConversationComposerSlot control={control} />
            </I18nProvider>
        </ThemeProvider>
    );
}

describe("ConversationControl reply draft per conversation", () => {
    it("keeps text and quote per conversation, cancels without losing text and focuses on reply", async () => {
        baseServer().install();
        const view = await render(<DraftHarness conversationId="conv_1" />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-input")).toBeTruthy(),
        );
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Draft in A",
        );
        await fireEvent.press(screen.getByTestId("probe-reply-a"));
        expect(screen.getByTestId("conversation-composer-reply-banner")).toBeTruthy();
        expect(screen.getByTestId("conversation-composer-context")).toBeTruthy();

        await view.rerender(<DraftHarness conversationId="conv_2" />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(""),
        );
        expect(screen.queryByTestId("conversation-composer-reply-banner")).toBeNull();
        await fireEvent.changeText(
            screen.getByTestId("conversation-composer-input"),
            "Draft in B",
        );
        await fireEvent.press(screen.getByTestId("probe-reply-b"));

        await view.rerender(<DraftHarness conversationId="conv_1" />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
                "Draft in A",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-reply-banner-quote-line").props.children,
        ).toContain("Quoted A");
        await fireEvent.press(screen.getByTestId("conversation-composer-reply-banner-cancel"));
        expect(screen.queryByTestId("conversation-composer-reply-banner")).toBeNull();
        expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
            "Draft in A",
        );

        await view.rerender(<DraftHarness conversationId="conv_2" />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
                "Draft in B",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-reply-banner-quote-line").props.children,
        ).toContain("Quoted B");
        await view.unmount();

        await render(<DraftHarness conversationId="conv_2" />);
        await waitFor(() =>
            expect(screen.getByTestId("conversation-composer-input").props.value).toBe(
                "Draft in B",
            ),
        );
        expect(
            screen.getByTestId("conversation-composer-reply-banner-quote-line").props.children,
        ).toContain("Quoted B");
    });
});
