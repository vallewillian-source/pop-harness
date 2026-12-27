jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

const mockPush = jest.fn();
const mockBack = jest.fn();
const mockReplace = jest.fn();
const mockRouter = {
    push: mockPush,
    back: mockBack,
    replace: mockReplace,
    canGoBack: jest.fn(() => true),
};
jest.mock("expo-router", () => ({
    useRouter: () => mockRouter,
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

import "../../ui/testMocks";
import { useState, type ReactElement } from "react";
import { act, fireEvent, screen, waitFor } from "@testing-library/react-native";
import { Dimensions, Platform, StyleSheet } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import type { ContactChannel } from "@console/api/contacts";
import { configurePlatform } from "@console/platform";
import { setToken } from "@console/api/client";
import { FakeServer, apiError } from "@console/testing/server";
import { contacts as ptBRContacts } from "@console/i18n/pt-BR/contacts";
import { setLocale, translate } from "../../i18n";
import { spacing } from "../../theme";
import { Button } from "../../ui";
import { installKeyboardMock } from "../../ui/testMocks";
import { flattenedStyle, positiveBorderWidths } from "../../ui/testStyles";
import { renderWithTheme } from "../../ui/testUtils";
import {
    StartConversationSheet,
    contactConversationPath,
    startChannelAction,
} from "./StartConversationSheet";

const ORG = "org_screen";
const CONTACT_ID = "ct_1";
const CHANNELS_PATH = `/admin/v1/orgs/${ORG}/contacts/${CONTACT_ID}/channels`;
const CONVERSATIONS_PATH = `/admin/v1/orgs/${ORG}/contacts/${CONTACT_ID}/conversations`;

function channel(overrides: Partial<ContactChannel> = {}): ContactChannel {
    return {
        integration_id: "int_shop",
        label: "Fictional Store",
        kind: "whatsapp",
        personal: false,
        status: "active",
        connection_state: "connected",
        available: true,
        open_conversation_id: null,
        reason: null,
        ...overrides,
    };
}

function channelsResponse(items: ContactChannel[]) {
    return { status: 200, body: { items } };
}

function startedResponse(conversationId = "cv_new", messageId = "msg_new") {
    return { status: 201, body: { conversation_id: conversationId, message_id: messageId } };
}

function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

function defaultFetch(input: string | URL | Request, init?: RequestInit) {
    return globalThis.fetch(input, init);
}

type FocusMock = {
    subscribe: (listener: () => void) => () => void;
    isVisible: () => boolean;
};

const focusListeners = new Set<() => void>();
const focusMock: FocusMock = {
    subscribe: (listener) => {
        focusListeners.add(listener);
        return () => {
            focusListeners.delete(listener);
        };
    },
    isVisible: () => true,
};

function emitFocus() {
    for (const listener of [...focusListeners]) listener();
}

type HarnessProps = {
    startOpen?: boolean;
    contactName?: string;
    onStarted?: (conversationId: string) => void;
};

function Harness({ startOpen = true, contactName = "Alice Novak", onStarted }: HarnessProps) {
    const [open, setOpen] = useState(startOpen);
    return (
        <>
            <Button testID="open-dialog" onPress={() => setOpen(true)}>
                Open dialog
            </Button>
            <StartConversationSheet
                orgId={ORG}
                contactId={CONTACT_ID}
                contactName={contactName}
                visible={open}
                onClose={() => setOpen(false)}
                onStarted={onStarted}
            />
        </>
    );
}

function renderSheet(props: HarnessProps = {}) {
    return renderWithTheme(<Harness {...props} />);
}

function withInsets(ui: ReactElement, insets: EdgeInsets) {
    return renderWithTheme(
        <SafeAreaInsetsContext.Provider value={insets}>{ui}</SafeAreaInsetsContext.Provider>,
    );
}

function input() {
    return screen.getByTestId("start-conversation-text-input");
}

async function pressSend() {
    await fireEvent.press(screen.getByTestId("start-conversation-send"));
}

async function typeMessage(value: string) {
    await fireEvent.changeText(input(), value);
}

function selectedChannelId(): string | null {
    const radios = screen.queryAllByTestId(/^start-conversation-channel-int_/);
    for (const radio of radios) {
        if (radio.props.accessibilityState?.checked === true) {
            return String(radio.props.testID).replace("start-conversation-channel-", "");
        }
    }
    return null;
}

beforeEach(() => {
    setLocale("en-US");
    setToken("poph_test_token");
    mockPush.mockReset();
    mockBack.mockReset();
    mockReplace.mockReset();
    mockRouter.canGoBack.mockReset();
    mockRouter.canGoBack.mockReturnValue(true);
    focusListeners.clear();
    configurePlatform({ fetch: defaultFetch as never, appFocus: focusMock });
});

afterEach(() => {
    setToken(null);
    focusListeners.clear();
});

describe("StartConversationSheet helpers", () => {
    it("maps channel state to the send, open or blocked action", () => {
        expect(startChannelAction(channel())).toBe("send");
        expect(
            startChannelAction(
                channel({ available: false, open_conversation_id: "cv_open", reason: "conversation_exists" }),
            ),
        ).toBe("open");
        expect(
            startChannelAction(channel({ available: false, reason: "channel_disconnected" })),
        ).toBe("blocked");
    });

    it("builds the company and personal line conversation routes", () => {
        expect(contactConversationPath("org 1", "cv/1", false)).toBe(
            "/orgs/org%201/inbox/cv%2F1",
        );
        expect(contactConversationPath("org 1", "cv/1", true)).toBe(
            "/orgs/org%201/internal/line/cv%2F1",
        );
    });
});

describe("StartConversationSheet", () => {
    it("preselects the only compatible channel and sends nothing when the sheet opens", async () => {
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .install();
        await renderSheet({ startOpen: false });
        expect(server.callsFor("GET", CHANNELS_PATH)).toHaveLength(0);

        await fireEvent.press(screen.getByTestId("open-dialog"));
        const row = await screen.findByTestId("start-conversation-channel-int_shop");
        expect(row.props.accessibilityRole).toBe("radio");
        expect(row.props.accessibilityLabel).toBe(
            "WhatsApp, Fictional Store, Owner unavailable, Connected",
        );
        expect(row.props.accessibilityState).toEqual({ checked: true, disabled: false });
        expect(selectedChannelId()).toBe("int_shop");
        expect(screen.getByTestId("contact-start-conversation").props.role).toBe("dialog");
        expect(screen.getByTestId("contact-start-conversation").props["aria-modal"]).toBe(true);
        expect(screen.getByTestId("contact-start-conversation").props.accessibilityLabel).toBe(
            translate("contacts.newConversation"),
        );
        expect(screen.getByText("Alice Novak")).toBeTruthy();
        expect(screen.getByText(translate("contacts.chooseChannel"))).toBeTruthy();
        expect(screen.getByTestId("start-conversation-send").props.accessibilityState).toMatchObject({
            disabled: true,
            busy: false,
        });
        expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
        expect(server.callsFor("GET", CHANNELS_PATH)).toHaveLength(1);
        expect(positiveBorderWidths(row.props.style)).toEqual([]);
        expect(flattenedStyle(row.props.style).minHeight).toBeGreaterThanOrEqual(44);
    });

    it("identifies lines and owners without substituting private ids or contact numbers", async () => {
        new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([
                channel({ primary_identifier: "5511912345678", owner_kind: "agent", owner_display_name: "Sam" }),
                channel({ integration_id: "line_b", owner_kind: "member", owner_display_name: "Alex", connection_state: "connecting" }),
                channel({ integration_id: "line_c", kind: "future", label: "", owner_kind: "member", connection_state: "unknown" }),
            ]))
            .install();
        await renderSheet();
        const first = await screen.findByTestId("start-conversation-channel-int_shop");
        expect(first.props.accessibilityLabel).toBe(
            "WhatsApp, +55 (11) 91234-5678, Fictional Store, Assistant · Sam, Connected",
        );
        for (const label of ["+55 (11) 91234-5678", "Assistant · Sam", "Internal user · Alex", "Connecting…",
            "Channel", "Identifier unavailable", "Internal user", "Connection status unavailable"]) {
            expect(screen.getByText(label)).toBeTruthy();
        }
        expect(screen.getByTestId("start-conversation-channel-line_c").props.accessibilityLabel)
            .not.toContain("line_c");
        expect(screen.queryByTestId("start-conversation-text-input")).toBeNull();
    });

    it("leaves several channels unselected and shows send only after a channel is chosen", async () => {
        new FakeServer()
            .respond(
                "GET",
                CHANNELS_PATH,
                channelsResponse([
                    channel(),
                    channel({ integration_id: "int_2", label: "Support Line" }),
                ]),
            )
            .install();
        await renderSheet();
        const store = await screen.findByTestId("start-conversation-channel-int_shop");
        const support = screen.getByTestId("start-conversation-channel-int_2");
        expect(store.props.accessibilityState).toEqual({ checked: false, disabled: false });
        expect(support.props.accessibilityState).toEqual({ checked: false, disabled: false });
        expect(screen.queryByTestId("start-conversation-send")).toBeNull();
        expect(screen.queryByTestId("start-conversation-open")).toBeNull();

        await fireEvent.press(support);
        expect(support.props.accessibilityState).toEqual({ checked: true, disabled: false });
        expect(store.props.accessibilityState).toEqual({ checked: false, disabled: false });
        await typeMessage("Hello there");
        expect(screen.getByTestId("start-conversation-send").props.accessibilityState).toMatchObject({
            disabled: false,
            busy: false,
        });
    });

    it("sends once on a double tap, blocks every control while sending and navigates to the new conversation", async () => {
        const onStarted = jest.fn();
        const gate = deferred<void>();
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, startedResponse("cv_new"))
            .install();
        configurePlatform({
            fetch: async (input: string | URL | Request, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                if ((init?.method ?? "GET").toUpperCase() === "POST" && url.includes("/conversations")) {
                    await gate.promise;
                }
                return globalThis.fetch(input, init);
            },
        });
        await renderSheet({ onStarted });
        await screen.findByTestId("start-conversation-channel-int_shop");
        await typeMessage("Hello there");

        await fireEvent.press(screen.getByTestId("start-conversation-send"));

        await waitFor(() =>
            expect(screen.getByTestId("start-conversation-send").props.accessibilityState).toMatchObject({
                disabled: true,
                busy: true,
            }),
        );
        await fireEvent.press(screen.getByTestId("start-conversation-send"));
        expect(screen.getByText(translate("contacts.sending"))).toBeTruthy();
        expect(input().props.editable).toBe(false);
        expect(
            screen.getByTestId("start-conversation-channel-int_shop").props.accessibilityState,
        ).toEqual({ checked: true, disabled: true });
        await fireEvent.press(screen.getByTestId("contact-start-conversation-close"));
        expect(screen.getByTestId("contact-start-conversation")).toBeTruthy();

        await act(async () => {
            gate.resolve();
        });

        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/cv_new`),
        );
        await waitFor(() => expect(screen.queryByTestId("contact-start-conversation")).toBeNull());
        expect(onStarted).toHaveBeenCalledWith("cv_new");
        expect(mockPush).toHaveBeenCalledTimes(1);
        const requests = server.callsFor("POST", CONVERSATIONS_PATH);
        expect(requests).toHaveLength(1);
        const body = requests[0]?.body as Record<string, unknown>;
        expect(body["integration_id"]).toBe("int_shop");
        expect(body["text"]).toBe("Hello there");
        expect(typeof body["client_message_id"]).toBe("string");
        expect(String(body["client_message_id"]).length).toBeGreaterThan(0);
        expect(String(body["client_message_id"]).length).toBeLessThanOrEqual(128);
    });

    it.each([
        { personal: false, expected: `/orgs/${ORG}/inbox/cv_new` },
        { personal: true, expected: `/orgs/${ORG}/internal/line/cv_new` },
    ])(
        "opens the conversation route after sending (personal=$personal)",
        async ({ personal, expected }) => {
            new FakeServer()
                .respond("GET", CHANNELS_PATH, channelsResponse([channel({ personal })]))
                .respond("POST", CONVERSATIONS_PATH, startedResponse("cv_new"))
                .install();
            await renderSheet();
            await screen.findByTestId("start-conversation-channel-int_shop");
            await typeMessage("Hello there");
            await fireEvent.press(screen.getByTestId("start-conversation-send"));
            await waitFor(() => expect(mockPush).toHaveBeenCalledWith(expected));
            await waitFor(() => expect(screen.queryByTestId("contact-start-conversation")).toBeNull());
        },
    );

    it("personal line of the owner sends to the personal route and a hidden personal line answers 404", async () => {
        new FakeServer()
            .respond(
                "GET",
                CHANNELS_PATH,
                channelsResponse([channel({ personal: true, label: "My WhatsApp" })]),
            )
            .respond("POST", CONVERSATIONS_PATH, startedResponse("cv_personal"))
            .install();
        await renderSheet();
        const row = await screen.findByTestId("start-conversation-channel-int_shop");
        expect(row.props.accessibilityState).toEqual({ checked: true, disabled: false });
        await typeMessage("Hello owner line");
        await fireEvent.press(screen.getByTestId("start-conversation-send"));
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/internal/line/cv_personal`),
        );
        await waitFor(() => expect(screen.queryByTestId("contact-start-conversation")).toBeNull());

        new FakeServer()
            .respond(
                "GET",
                CHANNELS_PATH,
                apiError(404, "not_found", "contact not found"),
            )
            .install();
        await renderSheet({ startOpen: false });
        await fireEvent.press(screen.getByTestId("open-dialog"));
        expect(await screen.findByTestId("start-conversation-not-found")).toBeTruthy();
        expect(screen.getByText(translate("contacts.errNotFound"))).toBeTruthy();
        expect(screen.queryByTestId("start-conversation-channel-int_shop")).toBeNull();
    });

    it.each([
        { personal: false, expected: `/orgs/${ORG}/inbox/cv_open` },
        { personal: true, expected: `/orgs/${ORG}/internal/line/cv_open` },
    ])(
        "turns the action into Open conversation when one is already open and sends nothing (personal=$personal)",
        async ({ personal, expected }) => {
            const server = new FakeServer()
                .respond(
                    "GET",
                    CHANNELS_PATH,
                    channelsResponse([
                        channel({
                            personal,
                            available: false,
                            reason: "conversation_exists",
                            open_conversation_id: "cv_open",
                        }),
                    ]),
                )
                .install();
            await renderSheet();
            expect(await screen.findByText(translate("contacts.errConversationExists"))).toBeTruthy();
            expect(
                screen.getByTestId("start-conversation-channel-int_shop").props.accessibilityState,
            ).toEqual({ checked: true, disabled: false });
            expect(screen.queryByTestId("start-conversation-send")).toBeNull();
            const open = screen.getByTestId("start-conversation-open");
            expect(open.props.accessibilityLabel).toBe("Open conversation");
            await fireEvent.press(open);
            expect(mockPush).toHaveBeenCalledWith(expected);
            expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
            await waitFor(() =>
                expect(screen.queryByTestId("contact-start-conversation")).toBeNull(),
            );
        },
    );

    it("blocks a hidden open conversation without offering open or send", async () => {
        new FakeServer()
            .respond(
                "GET",
                CHANNELS_PATH,
                channelsResponse([
                    channel({
                        available: false,
                        reason: "conversation_exists",
                        open_conversation_id: null,
                    }),
                ]),
            )
            .install();
        await renderSheet();
        expect(await screen.findByText(translate("contacts.errConversationExists"))).toBeTruthy();
        expect(
            screen.getByTestId("start-conversation-channel-int_shop").props.accessibilityState,
        ).toEqual({ checked: false, disabled: true });
        expect(screen.queryByTestId("start-conversation-send")).toBeNull();
        expect(screen.queryByTestId("start-conversation-open")).toBeNull();
    });

    it("shows a disconnected channel disabled with its reason and hides send", async () => {
        new FakeServer()
            .respond(
                "GET",
                CHANNELS_PATH,
                channelsResponse([
                    channel({
                        available: false,
                        reason: "channel_disconnected",
                        connection_state: "close",
                    }),
                ]),
            )
            .install();
        await renderSheet();
        const row = await screen.findByTestId("start-conversation-channel-int_shop");
        expect(row.props.accessibilityState).toEqual({ checked: false, disabled: true });
        expect(row.props.accessibilityHint).toBe(translate("contacts.errChannelDisconnected"));
        expect(screen.getByText(translate("contacts.errChannelDisconnected"))).toBeTruthy();
        expect(screen.queryByTestId("start-conversation-send")).toBeNull();
        expect(screen.queryByTestId("start-conversation-open")).toBeNull();
        await fireEvent.press(row);
        expect(row.props.accessibilityState).toEqual({ checked: false, disabled: true });
    });

    it("shows the empty message when the contact has no compatible channel", async () => {
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([]))
            .install();
        await renderSheet();
        expect(await screen.findByTestId("start-conversation-empty")).toBeTruthy();
        expect(screen.getByText(translate("contacts.noChannels"))).toBeTruthy();
        expect(screen.queryByTestId("start-conversation-send")).toBeNull();
        expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
    });

    it("shows loading while channels load, then the channel list", async () => {
        const gate = deferred<void>();
        new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .install();
        configurePlatform({
            fetch: async (input: string | URL | Request, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                if (url.includes(CHANNELS_PATH)) await gate.promise;
                return globalThis.fetch(input, init);
            },
        });
        await renderSheet();
        const loading = screen.getByTestId("start-conversation-loading");
        expect(loading.props.accessibilityLabel).toBe(translate("contacts.loadingChannels"));
        expect(loading.props.accessibilityState).toEqual({ busy: true });
        expect(screen.queryByTestId("start-conversation-send")).toBeNull();
        await act(async () => {
            gate.resolve();
        });
        expect(await screen.findByTestId("start-conversation-channel-int_shop")).toBeTruthy();
    });

    it("shows a channels load error and retries without closing", async () => {
        let attempts = 0;
        new FakeServer()
            .respond("GET", CHANNELS_PATH, () => {
                attempts += 1;
                if (attempts === 1) return apiError(500, "internal", "channels unavailable");
                return channelsResponse([channel()]);
            })
            .install();
        await renderSheet();
        expect(await screen.findByTestId("start-conversation-channels-error")).toBeTruthy();
        expect(screen.getByText(translate("contacts.channelsError"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("start-conversation-channels-retry"));
        expect(await screen.findByTestId("start-conversation-channel-int_shop")).toBeTruthy();
        expect(attempts).toBe(2);
        expect(screen.getByTestId("contact-start-conversation")).toBeTruthy();
    });

    const errorCases: Array<{
        label: string;
        status: number;
        code: string;
        details: unknown;
        messageKey: string;
        sendVisible: boolean;
        openVisible?: boolean;
    }> = [
        {
            label: "conversation exists with a visible conversation",
            status: 409,
            code: "conversation_exists",
            details: { conversation_id: "cv_shared" },
            messageKey: "contacts.errConversationExists",
            sendVisible: false,
            openVisible: true,
        },
        {
            label: "conversation exists without a conversation id",
            status: 409,
            code: "conversation_exists",
            details: null,
            messageKey: "contacts.errConversationExists",
            sendVisible: false,
        },
        {
            label: "channel disconnected",
            status: 409,
            code: "channel_disconnected",
            details: { integration_id: "int_shop" },
            messageKey: "contacts.errChannelDisconnected",
            sendVisible: false,
        },
        {
            label: "number not on the channel",
            status: 409,
            code: "not_on_channel",
            details: null,
            messageKey: "contacts.errNotOnChannel",
            sendVisible: false,
        },
        {
            label: "channel not compatible",
            status: 409,
            code: "not_compatible",
            details: null,
            messageKey: "contacts.errNotCompatible",
            sendVisible: false,
        },
        {
            label: "idempotency conflict",
            status: 409,
            code: "idempotency_conflict",
            details: null,
            messageKey: "contacts.errIdempotencyConflict",
            sendVisible: true,
        },
        {
            label: "channel check failed",
            status: 503,
            code: "channel_check_failed",
            details: null,
            messageKey: "contacts.errChannelCheckFailed",
            sendVisible: true,
        },
        {
            label: "contact not found",
            status: 404,
            code: "not_found",
            details: null,
            messageKey: "contacts.errNotFound",
            sendVisible: false,
        },
        {
            label: "forbidden",
            status: 403,
            code: "forbidden",
            details: null,
            messageKey: "contacts.errForbidden",
            sendVisible: false,
        },
    ];

    it.each(errorCases)(
        "shows the catalog message and keeps the typed text: $label",
        async ({ status, code, details, messageKey, sendVisible, openVisible = false }) => {
            const server = new FakeServer()
                .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
                .respond("POST", CONVERSATIONS_PATH, apiError(status, code, "server message", details))
                .install();
            await renderSheet();
            await screen.findByTestId("start-conversation-channel-int_shop");
            await typeMessage("Hello there");
            await pressSend();

            const alert = await screen.findByTestId("start-conversation-error");
            expect(alert.props.role).toBe("alert");
            expect(screen.getByText(translate(messageKey))).toBeTruthy();
            expect(input().props.value).toBe("Hello there");
            if (sendVisible) {
                expect(
                    screen.getByTestId("start-conversation-send").props.accessibilityState,
                ).toMatchObject({ disabled: false, busy: false });
            } else {
                expect(screen.queryByTestId("start-conversation-send")).toBeNull();
            }
            if (openVisible) {
                const open = screen.getByTestId("start-conversation-open");
                expect(open.props.accessibilityLabel).toBe("Open conversation");
                await fireEvent.press(open);
                expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/cv_shared`);
                expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(1);
            }
        },
    );

    it("keeps the client_message_id across retries and rotates it only after a definitive error changes the text or channel", async () => {
        let calls = 0;
        const server = new FakeServer()
            .respond(
                "GET",
                CHANNELS_PATH,
                channelsResponse([
                    channel(),
                    channel({ integration_id: "int_2", label: "Support Line" }),
                ]),
            )
            .respond("POST", CONVERSATIONS_PATH, () => {
                calls += 1;
                if (calls === 1) return apiError(503, "channel_check_failed", "verify failed");
                return apiError(409, "idempotency_conflict", "conflict");
            })
            .install();
        await renderSheet();
        await fireEvent.press(await screen.findByTestId("start-conversation-channel-int_shop"));
        await typeMessage("First");

        await pressSend();
        expect(await screen.findByText(translate("contacts.errChannelCheckFailed"))).toBeTruthy();
        expect(input().props.value).toBe("First");

        await pressSend();
        await waitFor(() =>
            expect(screen.getByText(translate("contacts.errIdempotencyConflict"))).toBeTruthy(),
        );
        const bodies = server
            .callsFor("POST", CONVERSATIONS_PATH)
            .map((call) => call.body as Record<string, unknown>);
        expect(bodies).toHaveLength(2);
        expect(bodies[1]?.["client_message_id"]).toBe(bodies[0]?.["client_message_id"]);

        await typeMessage("First edited");
        await pressSend();
        await waitFor(() => expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(3));
        const third = server.callsFor("POST", CONVERSATIONS_PATH)[2]?.body as Record<string, unknown>;
        expect(third["text"]).toBe("First edited");
        expect(third["client_message_id"]).not.toBe(bodies[0]?.["client_message_id"]);

        await waitFor(() =>
            expect(screen.getByTestId("start-conversation-error")).toBeTruthy(),
        );
        await fireEvent.press(screen.getByTestId("start-conversation-channel-int_2"));
        await pressSend();
        await waitFor(() => expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(4));
        const fourth = server.callsFor("POST", CONVERSATIONS_PATH)[3]?.body as Record<string, unknown>;
        expect(fourth["integration_id"]).toBe("int_2");
        expect(fourth["client_message_id"]).not.toBe(third["client_message_id"]);
    });

    it("generates a fresh client_message_id on every opening of the sheet", async () => {
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, apiError(503, "channel_check_failed", "verify failed"))
            .install();
        await renderSheet();
        await screen.findByTestId("start-conversation-channel-int_shop");
        await typeMessage("Hello");
        await pressSend();
        await screen.findByText(translate("contacts.errChannelCheckFailed"));
        const first = server.callsFor("POST", CONVERSATIONS_PATH)[0]?.body as Record<string, unknown>;

        await fireEvent.press(screen.getByTestId("contact-start-conversation-close"));
        await waitFor(() => expect(screen.queryByTestId("contact-start-conversation")).toBeNull());

        await fireEvent.press(screen.getByTestId("open-dialog"));
        await screen.findByTestId("start-conversation-channel-int_shop");
        expect(input().props.value).toBe("");
        await typeMessage("Hello");
        await pressSend();
        await screen.findByText(translate("contacts.errChannelCheckFailed"));
        const second = server.callsFor("POST", CONVERSATIONS_PATH)[1]?.body as Record<string, unknown>;
        expect(second["client_message_id"]).not.toBe(first["client_message_id"]);
    });

    it("keeps the text and repeats with the same id after a network failure", async () => {
        let calls = 0;
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, () => {
                calls += 1;
                if (calls === 1) throw new Error("Network request failed");
                return startedResponse("cv_new");
            })
            .install();
        await renderSheet();
        await screen.findByTestId("start-conversation-channel-int_shop");
        await typeMessage("Hello there");
        await pressSend();

        const alert = await screen.findByTestId("start-conversation-error");
        expect(alert).toBeTruthy();
        expect(screen.getByText(translate("contacts.offline"))).toBeTruthy();
        expect(input().props.value).toBe("Hello there");
        expect(screen.getByTestId("start-conversation-send").props.accessibilityState).toMatchObject({
            disabled: false,
            busy: false,
        });

        await pressSend();
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/cv_new`),
        );
        const requests = server.callsFor("POST", CONVERSATIONS_PATH);
        expect(requests).toHaveLength(2);
        const bodies = requests.map((request) => request.body as Record<string, unknown>);
        expect(bodies[1]?.["client_message_id"]).toBe(bodies[0]?.["client_message_id"]);
        expect(bodies[1]?.["text"]).toBe("Hello there");
    });

    it("repeats the failed send with the same id when the app returns to the foreground and preserves the error state", async () => {
        let calls = 0;
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, () => {
                calls += 1;
                if (calls <= 2) throw new Error("Network request failed");
                return startedResponse("cv_new");
            })
            .install();
        await renderSheet();
        await screen.findByTestId("start-conversation-channel-int_shop");
        await typeMessage("Hello there");
        await pressSend();
        await screen.findByText(translate("contacts.offline"));

        await act(async () => {
            emitFocus();
        });
        await waitFor(() => expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(2));
        expect(screen.getByTestId("start-conversation-error")).toBeTruthy();
        expect(screen.getByText(translate("contacts.offline"))).toBeTruthy();
        expect(input().props.value).toBe("Hello there");
        expect(screen.getByTestId("start-conversation-send").props.accessibilityState).toMatchObject({
            disabled: false,
            busy: false,
        });

        await act(async () => {
            emitFocus();
        });

        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/cv_new`),
        );
        const requests = server.callsFor("POST", CONVERSATIONS_PATH);
        expect(requests).toHaveLength(3);
        const bodies = requests.map((request) => request.body as Record<string, unknown>);
        expect(bodies[1]?.["client_message_id"]).toBe(bodies[0]?.["client_message_id"]);
        expect(bodies[2]?.["client_message_id"]).toBe(bodies[0]?.["client_message_id"]);
        expect(mockPush).toHaveBeenCalledTimes(1);
    });

    it("keeps the loading state, repeats the in-flight send with the same id on foreground and opens once", async () => {
        const pending: Array<() => void> = [];
        const bodies: Record<string, unknown>[] = [];
        new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, startedResponse("cv_new"))
            .install();
        configurePlatform({
            fetch: async (input: string | URL | Request, init?: RequestInit) => {
                const url =
                    typeof input === "string"
                        ? input
                        : input instanceof URL
                          ? input.toString()
                          : input.url;
                if ((init?.method ?? "GET").toUpperCase() === "POST" && url.includes("/conversations")) {
                    if (typeof init?.body === "string") {
                        bodies.push(JSON.parse(init.body) as Record<string, unknown>);
                    }
                    return new Promise<Response>((resolve, reject) => {
                        pending.push(() => {
                            void globalThis.fetch(input, init).then(resolve, reject);
                        });
                    });
                }
                return globalThis.fetch(input, init);
            },
        });
        await renderSheet();
        await screen.findByTestId("start-conversation-channel-int_shop");
        await typeMessage("Hello there");
        await pressSend();

        await waitFor(() =>
            expect(screen.getByTestId("start-conversation-send").props.accessibilityState).toMatchObject({
                disabled: true,
                busy: true,
            }),
        );
        expect(pending).toHaveLength(1);

        await act(async () => {
            emitFocus();
        });
        await waitFor(() => expect(pending).toHaveLength(2));
        expect(bodies).toHaveLength(2);
        expect(bodies[1]?.["client_message_id"]).toBe(bodies[0]?.["client_message_id"]);
        expect(bodies[1]?.["text"]).toBe("Hello there");
        expect(screen.getByTestId("start-conversation-send").props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        expect(input().props.editable).toBe(false);

        await act(async () => {
            for (const release of pending) release();
        });
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/cv_new`),
        );
        expect(mockPush).toHaveBeenCalledTimes(1);
        await waitFor(() => expect(screen.queryByTestId("contact-start-conversation")).toBeNull());
    });

    it("keeps the sheet above the keyboard on a 360 dp layout with safe area insets", async () => {
        const keyboard = installKeyboardMock();
        const originalOS = Platform.OS;
        const original = Dimensions.get("window");
        Object.defineProperty(Platform, "OS", { value: "ios", configurable: true });
        await act(async () => {
            Dimensions.set({
                window: { ...original, width: 360, height: 640 },
                screen: { ...original, width: 360, height: 640 },
            });
        });
        try {
            new FakeServer()
                .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
                .install();
            const insets: EdgeInsets = { top: 24, right: 0, bottom: 24, left: 0 };
            await withInsets(<Harness />, insets);
            await screen.findByTestId("start-conversation-channel-int_shop");
            await typeMessage("Hello there");
            const dialog = screen.getByTestId("contact-start-conversation");
            expect(screen.getByTestId("contact-start-conversation-kav")).toBeTruthy();
            expect(StyleSheet.flatten(dialog.props.style).paddingBottom).toBe(
                spacing.xxl + insets.bottom,
            );
            expect(StyleSheet.flatten(dialog.props.style).maxHeight).toBe("100%");

            await act(async () => keyboard.emit("keyboardWillShow", 275));
            expect(StyleSheet.flatten(dialog.props.style).paddingBottom).toBe(spacing.xxl);
            expect(screen.getByTestId("start-conversation-channel-int_shop")).toBeTruthy();
            expect(input()).toBeTruthy();
            expect(screen.getByTestId("start-conversation-send")).toBeTruthy();
            expect(positiveBorderWidths(dialog.props.style)).toEqual([]);
            expect(
                flattenedStyle(screen.getByTestId("start-conversation-send").props.style).minHeight,
            ).toBeGreaterThanOrEqual(44);

            await act(async () => keyboard.emit("keyboardWillHide", 0));
            expect(StyleSheet.flatten(dialog.props.style).paddingBottom).toBe(
                spacing.xxl + insets.bottom,
            );
        } finally {
            keyboard.restore();
            Object.defineProperty(Platform, "OS", { value: originalOS, configurable: true });
            await act(async () => {
                Dimensions.set({ window: original, screen: original });
            });
        }
    });

    it("renders the Portuguese texts from the catalog", async () => {
        setLocale("pt-BR");
        new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, apiError(409, "conversation_exists", "exists", null))
            .install();
        await renderSheet();
        expect(await screen.findByText(ptBRContacts.newConversation)).toBeTruthy();
        expect(screen.getByText(ptBRContacts.chooseChannel)).toBeTruthy();
        expect(input().props.placeholder).toBe(ptBRContacts.messagePlaceholder);
        await typeMessage("Hello");
        expect(screen.getByTestId("start-conversation-send").props.accessibilityLabel).toBe(
            ptBRContacts.send,
        );
        await pressSend();
        expect(await screen.findByText(ptBRContacts.errConversationExists)).toBeTruthy();
        expect(input().props.value).toBe("Hello");
        expect(screen.queryByTestId("start-conversation-send")).toBeNull();
    });
});
