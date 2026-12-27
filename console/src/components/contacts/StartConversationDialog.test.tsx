import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../../i18n";
import { contacts as enUSContacts } from "../../i18n/en-US/contacts";
import { contacts as ptBRContacts } from "../../i18n/pt-BR/contacts";
import { apiError, FakeServer } from "../../testing/server";
import { waitForModalFocus } from "../../testing/modal";
import type { ContactChannel } from "../../api/contacts";
import { StartConversationDialog } from "./StartConversationDialog";

const ORG = "org_1";
const CONTACT_ID = "ct_1";
const CHANNELS_PATH = "/admin/v1/orgs/org_1/contacts/ct_1/channels";
const CONVERSATIONS_PATH = "/admin/v1/orgs/org_1/contacts/ct_1/conversations";

function channel(overrides: Partial<ContactChannel> = {}): ContactChannel {
    return {
        integration_id: "int_1",
        label: "Store Main",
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
    const promise = new Promise<T>((res) => {
        resolve = res;
    });
    return { promise, resolve };
}

function LocationProbe() {
    const location = useLocation();
    return <output data-testid="location">{location.pathname}</output>;
}

type HarnessProps = {
    onStarted?: (conversationId: string) => void;
};

function Harness({ onStarted }: HarnessProps) {
    const [open, setOpen] = useState(false);
    return (
        <>
            <button type="button" onClick={() => setOpen(true)}>
                Open dialog
            </button>
            <StartConversationDialog
                orgId={ORG}
                contactId={CONTACT_ID}
                contactName="Alice Novak"
                open={open}
                onClose={() => setOpen(false)}
                onStarted={onStarted}
            />
        </>
    );
}

function renderDialog(props: HarnessProps = {}) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
            <Harness {...props} />
            <LocationProbe />
        </MemoryRouter>,
    );
}

async function openDialog(user: ReturnType<typeof userEvent.setup>) {
    await user.click(screen.getByRole("button", { name: "Open dialog" }));
    const dialog = await screen.findByRole("dialog", { name: enUSContacts.newConversation });
    await waitForModalFocus();
    return dialog;
}

function messageBox(dialog: HTMLElement) {
    return within(dialog).getByRole("textbox", { name: enUSContacts.messageLabel });
}

afterEach(() => {
    vi.unstubAllGlobals();
    vi.useRealTimers();
});

describe("StartConversationDialog", () => {
    it("identifies visible lines and keeps owner roles without exposing personal labels", async () => {
        new FakeServer().respond("GET", CHANNELS_PATH, channelsResponse([
            channel({ primary_identifier: "5511912345678", owner_kind: "agent", owner_display_name: "Sam" }),
            channel({ integration_id: "second", personal: true, label: "Private alias", owner_kind: "member" }),
        ])).install();
        renderDialog();
        const dialog = await openDialog(userEvent.setup());
        expect(await within(dialog).findByRole("radio", {
            name: /WhatsApp, .55 .11. 91234-5678, Store Main, Assistant · Sam, Connected/,
        })).toBeEnabled();
        expect(within(dialog).getByRole("radio", { name: /My WhatsApp, Internal user, Connected/ })).toBeEnabled();
        expect(dialog).not.toHaveTextContent("Private alias");
    });

    it("preselects the only compatible channel and sends nothing when the dialog opens", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .install();
        renderDialog();
        const dialog = await openDialog(user);

        const radio = await within(dialog).findByRole("radio", { name: /Store Main/ });
        expect(radio).toBeChecked();
        expect(within(dialog).getByRole("button", { name: enUSContacts.send })).toBeDisabled();
        expect(server.callsFor("POST", "")).toHaveLength(0);
        expect(server.callsFor("GET", CHANNELS_PATH)).toHaveLength(1);
    });

    it("leaves several channels unselected and shows the send action only after one is chosen", async () => {
        const user = userEvent.setup();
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
        renderDialog();
        const dialog = await openDialog(user);

        const store = await within(dialog).findByRole("radio", { name: /Store Main/ });
        const support = within(dialog).getByRole("radio", { name: /Support Line/ });
        expect(store).not.toBeChecked();
        expect(support).not.toBeChecked();
        expect(within(dialog).queryByRole("button", { name: enUSContacts.send })).toBeNull();

        await user.click(support);
        expect(support).toBeChecked();
        await user.type(messageBox(dialog), "Hello there");
        expect(within(dialog).getByRole("button", { name: enUSContacts.send })).toBeEnabled();
    });

    it("sends once on a double click, blocks controls while sending and navigates to the new conversation", async () => {
        const user = userEvent.setup();
        const onStarted = vi.fn();
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, startedResponse("cv_new"))
            .install();
        const baseFetch = globalThis.fetch;
        const gate = deferred<void>();
        vi.stubGlobal(
            "fetch",
            vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
                const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
                if ((init?.method ?? "GET").toUpperCase() === "POST" && url.includes("/conversations")) {
                    await gate.promise;
                }
                return baseFetch(input, init);
            }),
        );
        renderDialog({ onStarted });
        const dialog = await openDialog(user);
        await within(dialog).findByRole("radio", { name: /Store Main/ });
        await user.type(messageBox(dialog), "Hello there");

        const send = within(dialog).getByRole("button", { name: enUSContacts.send });
        fireEvent.click(send);
        fireEvent.click(send);

        const sending = await within(dialog).findByRole("button", { name: enUSContacts.sending });
        expect(sending).toBeDisabled();
        expect(messageBox(dialog)).toBeDisabled();
        expect(within(dialog).getByRole("radio", { name: /Store Main/ })).toBeDisabled();

        await act(async () => {
            gate.resolve();
        });

        await waitFor(() =>
            expect(screen.getByTestId("location")).toHaveTextContent("/orgs/org_1/inbox/cv_new"),
        );
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(onStarted).toHaveBeenCalledWith("cv_new");
        const requests = server.callsFor("POST", CONVERSATIONS_PATH);
        expect(requests).toHaveLength(1);
        const body = requests[0]?.body as Record<string, unknown>;
        expect(body["integration_id"]).toBe("int_1");
        expect(body["text"]).toBe("Hello there");
        expect(typeof body["client_message_id"]).toBe("string");
        expect(String(body["client_message_id"]).length).toBeGreaterThan(0);
        expect(String(body["client_message_id"]).length).toBeLessThanOrEqual(128);
    });

    it.each([
        { personal: false, expected: "/orgs/org_1/inbox/cv_new" },
        { personal: true, expected: "/orgs/org_1/inbox/internal/line/cv_new" },
    ])(
        "navigates to the conversation after sending (personal=$personal)",
        async ({ personal, expected }) => {
            const user = userEvent.setup();
            new FakeServer()
                .respond("GET", CHANNELS_PATH, channelsResponse([channel({ personal })]))
                .respond("POST", CONVERSATIONS_PATH, startedResponse("cv_new"))
                .install();
            renderDialog();
            const dialog = await openDialog(user);
            await within(dialog).findByRole("radio", { name: personal ? /My WhatsApp/ : /Store Main/ });
            await user.type(messageBox(dialog), "Hello there");
            await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));
            await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(expected));
        },
    );

    it.each([
        { personal: false, expected: "/orgs/org_1/inbox/cv_open" },
        { personal: true, expected: "/orgs/org_1/inbox/internal/line/cv_open" },
    ])(
        "switches to open conversation when one is already open and sends nothing (personal=$personal)",
        async ({ personal, expected }) => {
            const user = userEvent.setup();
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
            renderDialog();
            const dialog = await openDialog(user);

            expect(await within(dialog).findByRole("radio", { name: personal ? /My WhatsApp/ : /Store Main/ })).toBeChecked();
            expect(within(dialog).getByText(enUSContacts.errConversationExists)).toBeInTheDocument();
            expect(within(dialog).queryByRole("button", { name: enUSContacts.send })).toBeNull();
            const open = within(dialog).getByRole("button", { name: enUSContacts.openConversation });
            await user.click(open);
            await waitFor(() => expect(screen.getByTestId("location")).toHaveTextContent(expected));
            expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
        },
    );

    it("shows a disconnected channel disabled with its reason and hides the send action from assistive tech", async () => {
        const user = userEvent.setup();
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
        renderDialog();
        const dialog = await openDialog(user);
        const radio = await within(dialog).findByRole("radio", { name: /Store Main/ });
        expect(radio).toBeDisabled();
        expect(within(dialog).getByText(enUSContacts.errChannelDisconnected)).toBeInTheDocument();
        expect(within(dialog).queryByRole("button", { name: enUSContacts.send })).toBeNull();
        expect(within(dialog).queryByRole("button", { name: enUSContacts.openConversation })).toBeNull();
    });

    it("blocks an open conversation that is not visible without offering open or send", async () => {
        const user = userEvent.setup();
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
        renderDialog();
        const dialog = await openDialog(user);
        const radio = await within(dialog).findByRole("radio", { name: /Store Main/ });
        expect(radio).toBeDisabled();
        expect(within(dialog).getByText(enUSContacts.errConversationExists)).toBeInTheDocument();
        expect(within(dialog).queryByRole("button", { name: enUSContacts.send })).toBeNull();
        expect(within(dialog).queryByRole("button", { name: enUSContacts.openConversation })).toBeNull();
    });

    it("shows the empty message when the contact has no compatible channel", async () => {
        const user = userEvent.setup();
        const server = new FakeServer().respond("GET", CHANNELS_PATH, channelsResponse([])).install();
        renderDialog();
        const dialog = await openDialog(user);
        expect(await within(dialog).findByText(enUSContacts.noChannels)).toBeInTheDocument();
        expect(within(dialog).queryByRole("radio")).toBeNull();
        expect(within(dialog).queryByRole("button", { name: enUSContacts.send })).toBeNull();
        expect(server.callsFor("POST", "")).toHaveLength(0);
    });

    it("shows a load error for the channels and retries without closing", async () => {
        const user = userEvent.setup();
        let attempts = 0;
        new FakeServer()
            .respond("GET", CHANNELS_PATH, () => {
                attempts += 1;
                if (attempts === 1) return apiError(500, "internal", "channels unavailable");
                return channelsResponse([channel()]);
            })
            .install();
        renderDialog();
        const dialog = await openDialog(user);
        expect(await within(dialog).findByText(enUSContacts.channelsError)).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: enUSContacts.retry }));
        expect(await within(dialog).findByRole("radio", { name: /Store Main/ })).toBeInTheDocument();
        expect(attempts).toBe(2);
    });

    const errorCases: Array<{
        label: string;
        status: number;
        code: string;
        details: unknown;
        messageKey: keyof typeof enUSContacts;
        sendVisible: boolean;
        openVisible?: boolean;
    }> = [
        {
            label: "conversation exists with a visible conversation",
            status: 409,
            code: "conversation_exists",
            details: { conversation_id: "cv_shared" },
            messageKey: "errConversationExists",
            sendVisible: false,
            openVisible: true,
        },
        {
            label: "conversation exists without a conversation id",
            status: 409,
            code: "conversation_exists",
            details: null,
            messageKey: "errConversationExists",
            sendVisible: false,
            openVisible: false,
        },
        {
            label: "channel disconnected",
            status: 409,
            code: "channel_disconnected",
            details: { integration_id: "int_1" },
            messageKey: "errChannelDisconnected",
            sendVisible: false,
        },
        {
            label: "number not on the channel",
            status: 409,
            code: "not_on_channel",
            details: null,
            messageKey: "errNotOnChannel",
            sendVisible: false,
        },
        {
            label: "channel not compatible",
            status: 409,
            code: "not_compatible",
            details: null,
            messageKey: "errNotCompatible",
            sendVisible: false,
        },
        {
            label: "idempotency conflict",
            status: 409,
            code: "idempotency_conflict",
            details: null,
            messageKey: "errIdempotencyConflict",
            sendVisible: true,
        },
        {
            label: "channel check failed",
            status: 503,
            code: "channel_check_failed",
            details: null,
            messageKey: "errChannelCheckFailed",
            sendVisible: true,
        },
        {
            label: "not found",
            status: 404,
            code: "not_found",
            details: null,
            messageKey: "errNotFound",
            sendVisible: false,
        },
        {
            label: "forbidden",
            status: 403,
            code: "forbidden",
            details: null,
            messageKey: "errForbidden",
            sendVisible: false,
        },
    ];

    it.each(errorCases)(
        "shows the catalog message, keeps the text and blocks according to the contract: $label",
        async ({ status, code, details, messageKey, sendVisible, openVisible = false }) => {
            const user = userEvent.setup();
            const server = new FakeServer()
                .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
                .respond("POST", CONVERSATIONS_PATH, apiError(status, code, "server message", details))
                .install();
            renderDialog();
            const dialog = await openDialog(user);
            const box = messageBox(dialog);
            await user.type(box, "Hello there");
            await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));

            const alert = await within(dialog).findByRole("alert");
            expect(alert).toHaveTextContent(enUSContacts[messageKey]);
            expect(box).toHaveValue("Hello there");

            if (sendVisible) {
                expect(within(dialog).getByRole("button", { name: enUSContacts.send })).toBeEnabled();
            } else {
                expect(within(dialog).queryByRole("button", { name: enUSContacts.send })).toBeNull();
            }
            if (openVisible) {
                const open = within(dialog).getByRole("button", { name: enUSContacts.openConversation });
                await user.click(open);
                await waitFor(() =>
                    expect(screen.getByTestId("location")).toHaveTextContent("/orgs/org_1/inbox/cv_shared"),
                );
                expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(1);
            }
        },
    );

    it("keeps the client_message_id across retries and rotates it only after a definitive error changes the text or channel", async () => {
        const user = userEvent.setup();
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
                if (calls === 1) {
                    return apiError(503, "channel_check_failed", "verify failed");
                }
                return apiError(409, "idempotency_conflict", "conflict");
            })
            .install();
        renderDialog();
        const dialog = await openDialog(user);
        await user.click(await within(dialog).findByRole("radio", { name: /Store Main/ }));
        const box = messageBox(dialog);
        await user.type(box, "First");

        await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));
        expect(await within(dialog).findByRole("alert")).toHaveTextContent(
            enUSContacts.errChannelCheckFailed,
        );
        expect(box).toHaveValue("First");

        await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));
        await waitFor(() =>
            expect(within(dialog).getByRole("alert")).toHaveTextContent(
                enUSContacts.errIdempotencyConflict,
            ),
        );
        const bodies = server.callsFor("POST", CONVERSATIONS_PATH).map((call) => call.body as Record<string, unknown>);
        expect(bodies).toHaveLength(2);
        expect(bodies[1]?.["client_message_id"]).toBe(bodies[0]?.["client_message_id"]);

        await user.type(box, " edited");
        await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));
        await waitFor(() => expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(3));
        const third = server.callsFor("POST", CONVERSATIONS_PATH)[2]?.body as Record<string, unknown>;
        expect(third["text"]).toBe("First edited");
        expect(third["client_message_id"]).not.toBe(bodies[0]?.["client_message_id"]);

        await within(dialog).findByRole("alert");
        await user.click(within(dialog).getByRole("radio", { name: /Support Line/ }));
        await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));
        await waitFor(() => expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(4));
        const fourth = server.callsFor("POST", CONVERSATIONS_PATH)[3]?.body as Record<string, unknown>;
        expect(fourth["integration_id"]).toBe("int_2");
        expect(fourth["client_message_id"]).not.toBe(third["client_message_id"]);
        expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(4);
    });

    it("generates a fresh client_message_id on every opening of the dialog", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, apiError(503, "channel_check_failed", "verify failed"))
            .install();
        renderDialog();
        let dialog = await openDialog(user);
        await within(dialog).findByRole("radio", { name: /Store Main/ });
        await user.type(messageBox(dialog), "Hello");
        await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));
        await within(dialog).findByRole("alert");
        const first = server.callsFor("POST", CONVERSATIONS_PATH)[0]?.body as Record<string, unknown>;

        await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

        dialog = await openDialog(user);
        await within(dialog).findByRole("radio", { name: /Store Main/ });
        expect(messageBox(dialog)).toHaveValue("");
        await user.type(messageBox(dialog), "Hello");
        await user.click(within(dialog).getByRole("button", { name: enUSContacts.send }));
        await within(dialog).findByRole("alert");
        const second = server.callsFor("POST", CONVERSATIONS_PATH)[1]?.body as Record<string, unknown>;
        expect(second["client_message_id"]).not.toBe(first["client_message_id"]);
    });

    it("returns focus to the trigger when Escape closes the dialog", async () => {
        const user = userEvent.setup();
        new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .install();
        renderDialog();
        const trigger = screen.getByRole("button", { name: "Open dialog" });
        await user.click(trigger);
        const dialog = await screen.findByRole("dialog", { name: enUSContacts.newConversation });
        await within(dialog).findByRole("radio", { name: /Store Main/ });
        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(trigger).toHaveFocus();
    });

    it("renders the dialog in Brazilian Portuguese", async () => {
        const user = userEvent.setup();
        act(() => setLocale("pt-BR"));
        new FakeServer()
            .respond("GET", CHANNELS_PATH, channelsResponse([channel()]))
            .respond("POST", CONVERSATIONS_PATH, apiError(409, "conversation_exists", "exists", null))
            .install();
        renderDialog();
        await user.click(screen.getByRole("button", { name: "Open dialog" }));
        const dialog = await screen.findByRole("dialog", { name: ptBRContacts.newConversation });
        await waitForModalFocus();
        const radio = await within(dialog).findByRole("radio", { name: /Store Main/ });
        expect(radio).toBeChecked();
        const box = within(dialog).getByRole("textbox", { name: ptBRContacts.messageLabel });
        expect(box).toHaveAttribute("placeholder", ptBRContacts.messagePlaceholder);
        await user.type(box, "Hello");
        await user.click(within(dialog).getByRole("button", { name: ptBRContacts.send }));
        expect(await within(dialog).findByRole("alert")).toHaveTextContent(
            ptBRContacts.errConversationExists,
        );
        expect(box).toHaveValue("Hello");
        expect(within(dialog).queryByRole("button", { name: ptBRContacts.send })).toBeNull();
    }, 20_000);
});
