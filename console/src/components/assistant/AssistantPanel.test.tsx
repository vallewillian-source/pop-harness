import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { FakeServer, apiError, textStream } from "../../testing/server";
import { AffordanceRegistry } from "../../assistant";
import { setLocale } from "../../i18n";
import { AssistantPanel } from "./AssistantPanel";

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_teste",
            level: "write",
            user: {
                id: "user_1",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        level: "write",
        canWrite: true,
        canAdmin: false,
    }),
}));

const ORG = "org_1";
const THREAD = {
    id: "thr_1",
    title: "Reception review",
    status: "open",
    conversation_id: "conv_1",
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_100_000,
    version: 1,
};

function frame(event: string, data: unknown): string {
    return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

function openStream(prefix: string): ReadableStream<Uint8Array> {
    const encoder = new TextEncoder();
    return new ReadableStream<Uint8Array>({
        start(controller) {
            controller.enqueue(encoder.encode(prefix));
        },
    });
}

type TrayOverrides = {
    id?: string;
    summary?: string;
    diff?: string;
    state?: string;
    destructive?: boolean;
    risk?: string;
};

function trayItem(overrides: TrayOverrides = {}) {
    return {
        id: overrides.id ?? "tray_1",
        thread_id: THREAD.id,
        turn_id: "turn_1",
        kind: "ui",
        affordance_id: "save",
        summary: overrides.summary ?? "Save the new greeting",
        diff: overrides.diff ?? '~ f greeting text "Greeting" ="Hello" (5c)',
        risk: overrides.risk ?? "R1",
        destructive: overrides.destructive ?? false,
        state: overrides.state ?? "pending",
        payload: {},
        error: null,
        created_at: 1_700_000_050_000,
        updated_at: 1_700_000_050_000,
        applied_at: null,
        version: 1,
    };
}

function baseServer(tray: unknown[] = []) {
    return new FakeServer()
        .respond("GET", `/assistant/threads?limit=50`, {
            status: 200,
            body: { items: [THREAD], next_cursor: null },
        })
        .respond("GET", `/assistant/threads/${THREAD.id}/tray`, {
            status: 200,
            body: { items: tray, next_cursor: null },
        });
}

function installStream(server: FakeServer, frames: string[]): FakeServer {
    return server.respond("POST", `/assistant/threads/${THREAD.id}/messages`, {
        status: 200,
        headers: { "content-type": "text/event-stream" },
        stream: textStream([frames.join("")]),
    });
}

function renderPanel(server: FakeServer, registry?: AffordanceRegistry) {
    server.install();
    return render(
        <AssistantPanel orgId={ORG} routeId="inbox.conversation" registry={registry} />,
    );
}

async function sendMessage(text: string): Promise<void> {
    const user = userEvent.setup();
    const field = screen.getByRole("textbox", { name: "Tell POP Bot what you need to solve" });
    await waitFor(() => expect(field).toBeEnabled());
    await user.type(field, text);
    await user.click(screen.getByRole("button", { name: "Send" }));
}

beforeEach(() => {
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("AssistantPanel", () => {
    it("streams the answer, shows the activity line and sends the ui-results", async () => {
        const server = baseServer().respond("POST", `/assistant/turns/turn_1/ui-results`, {
            status: 200,
            body: {
                call_id: "call_1",
                outcome: "unavailable",
                snapshot_diff: null,
                error: null,
            },
        });
        installStream(server, [
            frame("message.start", {
                thread_id: THREAD.id,
                turn_id: "turn_1",
                message_id: "msg_1",
            }),
            frame("message.text", { delta: "Ana Paula is waiting since 9:12." }),
            frame("message.text", { delta: " The oldest wait is 18 minutes." }),
            frame("ui.request", {
                call_id: "call_1",
                actions: [
                    { type: "focus", id: "conversation.composer" },
                    { type: "fill", id: "conversation.composer", value: "Hi Ana" },
                ],
            }),
            frame("message.end", {
                turn_id: "turn_1",
                state: "done",
                reason: null,
                resources: [
                    {
                        kind: "conversation",
                        ref: "conv_1",
                        title: "Ana Paula Ribeiro",
                        subtitle: "WhatsApp · Reception",
                        meta: "18 min",
                        urgent: true,
                    },
                ],
            }),
        ]);
        renderPanel(server);

        expect(await screen.findByText("POP Bot")).toBeInTheDocument();
        await sendMessage("How many conversations are waiting?");

        expect(
            await screen.findByText(
                "Ana Paula is waiting since 9:12. The oldest wait is 18 minutes.",
            ),
        ).toBeInTheDocument();
        expect(await screen.findByText("Activity · 2 steps")).toBeInTheDocument();
        expect(screen.getByText("Ana Paula Ribeiro")).toBeInTheDocument();
        expect(screen.getByText("WhatsApp · Reception")).toBeInTheDocument();
        expect(screen.getByText("18 min")).toBeInTheDocument();

        await waitFor(() => {
            const calls = server.callsFor("POST", "/ui-results");
            expect(calls).toHaveLength(1);
            expect(calls[0]?.body).toMatchObject({
                call_id: "call_1",
            });
            expect(["ok", "unavailable", "stale", "refused", "timeout"]).toContain(
                (calls[0]?.body as { outcome?: string }).outcome,
            );
        });
    });

    it("answers ui_read screen with the current portrait before the call timeout", async () => {
        const server = baseServer().respond("POST", `/assistant/turns/turn_1/ui-results`, {
            status: 200,
            body: {
                call_id: "call_read",
                outcome: "ok",
                snapshot_diff: null,
                error: null,
            },
        });
        installStream(server, [
            frame("message.start", {
                thread_id: THREAD.id,
                turn_id: "turn_1",
                message_id: "msg_1",
            }),
            frame("ui.request", {
                call_id: "call_read",
                actions: [{ type: "read", screen: true }],
            }),
            frame("message.end", {
                turn_id: "turn_1",
                state: "done",
                reason: null,
            }),
        ]);
        const registry = new AffordanceRegistry();
        registry.register({
            id: "inbox.send",
            kind: "commit",
            label: "Send",
            enabled: false,
            commit: { risk: "R2", destructive: false },
        });
        renderPanel(server, registry);
        await sendMessage("What is on my screen?");

        await waitFor(
            () => {
                const calls = server.callsFor("POST", "/ui-results");
                expect(calls).toHaveLength(1);
                expect(calls[0]?.body).toMatchObject({
                    call_id: "call_read",
                    outcome: "ok",
                });
                expect(
                    (calls[0]?.body as { snapshot_diff?: string }).snapshot_diff,
                ).toContain('c inbox.send commit "Send" risk=R2 (disabled)');
            },
            { timeout: 2_000 },
        );
    });

    it("opens and closes the tray and approves the two selected items", async () => {
        const items = [
            trayItem({ id: "tray_1", summary: "Save the greeting" }),
            trayItem({
                id: "tray_2",
                summary: "Save the transfer rule",
                diff: '~ f handoff toggle "Transfer to a human" =on',
            }),
        ];
        const server = baseServer(items).respond(
            "POST",
            `/assistant/threads/${THREAD.id}/tray/approve`,
            (call) => {
                const body = call.body as { items: string[] };
                return {
                    status: 200,
                    body: {
                        thread_id: THREAD.id,
                        applied: body.items.length,
                        stale: 0,
                        items: items.map((item) => ({ ...item, state: "applied" })),
                    },
                };
            },
        );
        const user = userEvent.setup();
        renderPanel(server);

        expect(await screen.findByText("2 changes ready")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Review" }));

        expect(screen.getByText("Save the greeting")).toBeInTheDocument();
        expect(screen.getByText("Save the transfer rule")).toBeInTheDocument();
        expect(screen.getByText(/Transfer to a human/)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Hide" }));
        expect(screen.queryByText("Save the greeting")).toBeNull();

        await user.click(screen.getByRole("button", { name: "Review" }));
        await user.click(screen.getByRole("button", { name: /^Approve$/ }));

        expect(await screen.findByText("✓ 2 changes applied")).toBeInTheDocument();
        const calls = server.callsFor("POST", `/tray/approve`);
        expect(calls).toHaveLength(1);
        expect((calls[0]?.body as { items: string[] }).items).toEqual(["tray_1", "tray_2"]);
    });

    it("asks for reauthentication on a destructive item and keeps the stale item unselectable", async () => {
        const items = [
            trayItem({
                id: "tray_destructive",
                summary: "Disconnect the WhatsApp channel",
                risk: "R3",
                destructive: true,
            }),
            trayItem({
                id: "tray_stale",
                summary: "Import two knowledge items",
                state: "stale",
            }),
        ];
        let approvals = 0;
        const server = baseServer(items)
            .respond("POST", `/assistant/threads/${THREAD.id}/tray/approve`, () => {
                approvals += 1;
                if (approvals === 1) {
                    return apiError(
                        403,
                        "reauth_required",
                        "reauthenticate before approving a destructive change",
                    );
                }
                return {
                    status: 200,
                    body: {
                        thread_id: THREAD.id,
                        applied: 1,
                        stale: 0,
                        items: items.map((item) => ({ ...item, state: "applied" })),
                    },
                };
            })
            .respond("POST", `/v1/auth/reauthenticate`, {
                status: 200,
                body: {
                    user: { id: "user_1", display_name: "Marina", email: "marina@example.com" },
                    organizations: [],
                    reauth_token: "proof_1",
                    auth_time: "2026-12-04T20:00:00.000000Z",
                    expires_at: "2026-12-04T20:05:00.000000Z",
                },
            });
        const user = userEvent.setup();
        renderPanel(server);

        expect(await screen.findByText("1 change ready")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Review" }));

        expect(screen.getByText("outdated — redo")).toBeInTheDocument();
        expect(
            screen.queryByRole("checkbox", { name: "Select Import two knowledge items" }),
        ).toBeNull();
        expect(
            screen.getByRole("checkbox", {
                name: "Select Disconnect the WhatsApp channel",
            }),
        ).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Approve all" }));
        expect(await screen.findByText("Confirm it is you")).toBeInTheDocument();

        const password = screen.getByLabelText("Password");
        await user.type(password, "correct horse");
        await user.click(screen.getByRole("button", { name: "Confirm and approve" }));

        expect(await screen.findByText("✓ 1 change applied")).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/auth/reauthenticate")).toHaveLength(1);
        expect(server.callsFor("POST", "/tray/approve")).toHaveLength(2);
    });

    it("stops the turn on Escape", async () => {
        const server = baseServer().respond("POST", `/assistant/turns/turn_1/cancel`, {
            status: 200,
            body: { turn_id: "turn_1", state: "cancelled" },
        });
        server.respond("POST", `/assistant/threads/${THREAD.id}/messages`, {
            status: 200,
            headers: { "content-type": "text/event-stream" },
            stream: openStream(
                frame("message.start", {
                    thread_id: THREAD.id,
                    turn_id: "turn_1",
                    message_id: "msg_1",
                }) + frame("message.text", { delta: "Working on it" }),
            ),
        });
        renderPanel(server);
        await sendMessage("Review the queue");

        expect(await screen.findByText("Working on it")).toBeInTheDocument();
        fireEvent.keyDown(window, { key: "Escape" });

        await waitFor(() => {
            expect(server.callsFor("POST", `/assistant/turns/turn_1/cancel`)).toHaveLength(1);
        });
        expect(await screen.findByText("Stopped.")).toBeInTheDocument();
    });

    it("shows the history list and starts a new conversation", async () => {
        const server = baseServer().respond("POST", `/assistant/threads`, {
            status: 201,
            body: {
                ...THREAD,
                id: "thr_2",
                title: "New conversation",
                created_at: 1_700_000_200_000,
                updated_at: 1_700_000_200_000,
            },
        });
        const user = userEvent.setup();
        renderPanel(server);

        await user.click(await screen.findByRole("button", { name: "Conversations with POP Bot" }));
        expect(await screen.findByText("Reception review")).toBeInTheDocument();
        expect(screen.getByText("Conversations with POP Bot")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "New conversation" }));
        expect(await screen.findByText("Start a conversation")).toBeInTheDocument();
    });

    it("sends on Enter, keeps Shift+Enter as a newline and ignores composition Enter", async () => {
        const server = baseServer();
        installStream(server, [
            frame("message.start", {
                thread_id: THREAD.id,
                turn_id: "turn_1",
                message_id: "msg_1",
            }),
            frame("message.end", { turn_id: "turn_1", state: "done", reason: null }),
        ]);
        renderPanel(server);
        const user = userEvent.setup();
        const field = screen.getByRole("textbox");
        await waitFor(() => expect(field).toBeEnabled());

        await user.type(field, "What is the queue?");
        await user.keyboard("{Shift>}{Enter}{/Shift}");
        expect((field as HTMLTextAreaElement).value).toContain("\n");
        expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(0);

        fireEvent.keyDown(field, { key: "Enter", isComposing: true });
        expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(0);

        fireEvent.keyDown(field, { key: "Enter", ctrlKey: true });
        await waitFor(() => {
            expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(1);
        });
        const body = server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)[0]
            ?.body as { text?: string };
        expect(body.text).toContain("What is the queue?");
    });

    it("sends only once when Enter is pressed twice in flight", async () => {
        const server = baseServer();
        server.respond("POST", `/assistant/threads/${THREAD.id}/messages`, {
            status: 200,
            headers: { "content-type": "text/event-stream" },
            stream: openStream(
                frame("message.start", {
                    thread_id: THREAD.id,
                    turn_id: "turn_1",
                    message_id: "msg_1",
                }),
            ),
        });
        renderPanel(server);
        const user = userEvent.setup();
        const field = screen.getByRole("textbox");
        await waitFor(() => expect(field).toBeEnabled());
        await user.type(field, "Check the queue");

        fireEvent.keyDown(field, { key: "Enter" });
        fireEvent.keyDown(field, { key: "Enter" });

        await waitFor(() => {
            expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(1);
        });
        expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(1);
    });

    it("toggles history and returns to chat without losing the draft or selection", async () => {
        const server = baseServer();
        renderPanel(server);
        const user = userEvent.setup();
        const field = screen.getByRole("textbox");
        await waitFor(() => expect(field).toBeEnabled());
        await user.type(field, "Draft for later");

        await user.click(screen.getByRole("button", { name: "History" }));
        expect(screen.getByRole("button", { name: "Return to chat" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "History" })).toBeNull();
        expect(screen.getByRole("button", { name: /Reception review/ })).toHaveAttribute(
            "aria-current",
            "true",
        );

        await user.click(screen.getByRole("button", { name: "Return to chat" }));
        expect(screen.getByRole("button", { name: "History" })).toBeInTheDocument();
        expect(screen.getByRole("textbox")).toHaveValue("Draft for later");

        await user.click(screen.getByRole("button", { name: "History" }));
        expect(screen.getByRole("button", { name: /Reception review/ })).toHaveAttribute(
            "aria-current",
            "true",
        );
    });

    it("fills an editable draft from a contextual suggestion without sending", async () => {
        const server = baseServer();
        renderPanel(server);
        const user = userEvent.setup();
        const summarize = await screen.findByRole("button", { name: "Summarize conversation" });
        await waitFor(() => expect(summarize).toBeEnabled());
        expect(screen.getByRole("button", { name: "Suggest reply" })).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "See what is left to solve" }),
        ).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Suggest reply" }));
        expect(screen.getByRole("textbox")).toHaveValue(
            "Write a draft reply for the open conversation in the tone of this service.",
        );
        expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(0);
    });

    it("shows general and assistant suggestion labels and localizes them in pt-BR", async () => {
        const server = baseServer();
        server.install();
        const general = render(<AssistantPanel orgId={ORG} routeId="home" />);
        expect(await screen.findByRole("button", { name: "View service queue" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Find a conversation" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "View active assistants" })).toBeInTheDocument();
        general.unmount();

        render(<AssistantPanel orgId={ORG} routeId="agents.list" />);
        expect(await screen.findByRole("button", { name: "Review instructions" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Create a test question" })).toBeInTheDocument();

        setLocale("pt-BR");
        expect(await screen.findByRole("button", { name: "Revisar instruções" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Criar pergunta de teste" })).toBeInTheDocument();
    });

    it("sends a pending prompt automatically once and reports it consumed", async () => {
        const server = baseServer().respond(
            "POST",
            `/assistant/threads/${THREAD.id}/messages`,
            () => ({
                status: 200,
                headers: { "content-type": "text/event-stream" },
                stream: textStream([
                    frame("message.start", {
                        thread_id: THREAD.id,
                        turn_id: "turn_1",
                        message_id: "msg_1",
                    }) +
                        frame("message.text", { delta: "The flow handles reception." }) +
                        frame("message.end", {
                            turn_id: "turn_1",
                            state: "done",
                            reason: null,
                        }),
                ]),
            }),
        );
        server.install();
        const onPromptConsumed = vi.fn();
        const view = render(
            <AssistantPanel
                orgId={ORG}
                routeId="flows.editor"
                variant="inbox"
                pendingPrompt={{ id: "prompt-1", text: "Describe this flow" }}
                onPromptConsumed={onPromptConsumed}
            />,
        );

        expect(await screen.findByText("The flow handles reception.")).toBeInTheDocument();
        expect(onPromptConsumed).toHaveBeenCalledTimes(1);
        expect(onPromptConsumed).toHaveBeenCalledWith("prompt-1");
        expect(view.container.querySelector(".poph-assistant--inbox")).not.toBeNull();
        const calls = server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`);
        expect(calls).toHaveLength(1);
        expect((calls[0]?.body as { text?: string }).text).toContain("Describe this flow");

        view.rerender(
            <AssistantPanel
                orgId={ORG}
                routeId="flows.editor"
                variant="inbox"
                pendingPrompt={{ id: "prompt-1", text: "Describe this flow" }}
                onPromptConsumed={onPromptConsumed}
            />,
        );
        await new Promise((resolve) => setTimeout(resolve, 50));

        expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(1);
        expect(onPromptConsumed).toHaveBeenCalledTimes(1);
    });

    describe("server tools", () => {
        const searching = () => screen.queryByRole("img", { name: "Searching" });
        const thinking = () => screen.queryByRole("img", { name: "Thinking" });
        const started = frame("message.start", { thread_id: THREAD.id, turn_id: "turn_tools", message_id: "msg_tools" });
        const ended = frame("message.end", { turn_id: "turn_tools", state: "done", reason: null, resources: [] });
        const toolStart = frame("tool.start", { id: "tool-1", tool: "query" });
        const toolEnd = (state = "ok") => frame("tool.end", { id: "tool-1", tool: "query", state });

        async function talk() {
            const encoder = new TextEncoder();
            let line!: ReadableStreamDefaultController<Uint8Array>;
            const server = baseServer()
                .respond("POST", `/assistant/threads/${THREAD.id}/messages`, () => ({
                    status: 200,
                    headers: { "content-type": "text/event-stream" },
                    stream: new ReadableStream<Uint8Array>({
                        start(controller) {
                            line = controller;
                        },
                    }),
                }))
                .respond("POST", "/cancel", { status: 200, body: {} });
            renderPanel(server);
            await sendMessage("Look it up");
            await waitFor(() => expect(line).toBeDefined());
            const push = (...frames: string[]) => line.enqueue(encoder.encode(frames.join("")));
            push(started);
            return { push, close: () => line.close(), fail: () => line.error(new TypeError("network error")) };
        }

        it("searches between tool.start and tool.end and never delays the answer", async () => {
            const { push } = await talk();
            await waitFor(() => expect(thinking()).toBeInTheDocument());
            push(toolStart);
            await waitFor(() => expect(searching()).toBeInTheDocument());
            push(toolEnd(), frame("message.text", { delta: "Two conversations." }));
            expect(await screen.findByText("Two conversations.")).toBeInTheDocument();
            expect(searching()).toBeNull();
            expect(screen.getByRole("img", { name: "Writing the reply" })).toBeInTheDocument();
            push(ended);
            await waitFor(() => expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument());
        });

        it("still shows a search that started and ended in the same chunk", async () => {
            const { push } = await talk();
            push(toolStart, toolEnd());
            await waitFor(() => expect(searching()).toBeInTheDocument());
        });

        it.each(["failed", "timeout"])("does not report a tool that ends as %s as an error", async (state) => {
            const { push } = await talk();
            push(toolStart, toolEnd(state));
            await waitFor(() => expect(searching()).toBeInTheDocument());
            expect(screen.queryByRole("alert")).toBeNull();
            push(frame("message.text", { delta: "I could not look it up." }), ended);
            expect(await screen.findByText("I could not look it up.")).toBeInTheDocument();
            expect(screen.queryByRole("alert")).toBeNull();
        });

        it.each([
            ["message.end", (line: Awaited<ReturnType<typeof talk>>) => line.push(ended)],
            ["error", (line: Awaited<ReturnType<typeof talk>>) => line.push(frame("error", { code: "failed", message: "Broken" }))],
            ["the end of the stream", (line: Awaited<ReturnType<typeof talk>>) => line.close()],
            ["a dropped connection", (line: Awaited<ReturnType<typeof talk>>) => line.fail()],
            ["the stop button", () => fireEvent.keyDown(window, { key: "Escape" })],
            ["a new conversation", () => fireEvent.click(screen.getByRole("button", { name: "New conversation" }))],
        ])("stops searching on %s", async (_, finish) => {
            const line = await talk();
            line.push(toolStart);
            await waitFor(() => expect(searching()).toBeInTheDocument());
            finish(line);
            await waitFor(() => expect(searching()).toBeNull());
        });

        it("ignores the tools of a conversation the person left", async () => {
            const { push } = await talk();
            await waitFor(() => expect(thinking()).toBeInTheDocument());
            fireEvent.click(screen.getByRole("button", { name: "New conversation" }));
            push(toolStart, frame("tray.update", { thread_id: THREAD.id, items: [trayItem()] }));
            expect(await screen.findByText(/1 change/i)).toBeInTheDocument();
            expect(searching()).toBeNull();
        });
    });

    it("sends a second pending prompt under a new id", async () => {
        let replies = 0;
        const server = baseServer().respond(
            "POST",
            `/assistant/threads/${THREAD.id}/messages`,
            () => {
                replies += 1;
                return {
                    status: 200,
                    headers: { "content-type": "text/event-stream" },
                    stream: textStream([
                        frame("message.start", {
                            thread_id: THREAD.id,
                            turn_id: `turn_${replies}`,
                            message_id: `msg_${replies}`,
                        }) +
                            frame("message.text", {
                                delta: replies === 1 ? "First reply." : "Second reply.",
                            }) +
                            frame("message.end", {
                                turn_id: `turn_${replies}`,
                                state: "done",
                                reason: null,
                            }),
                    ]),
                };
            },
        );
        server.install();
        const onPromptConsumed = vi.fn();
        const view = render(
            <AssistantPanel
                orgId={ORG}
                routeId="flows.editor"
                variant="inbox"
                pendingPrompt={{ id: "prompt-1", text: "First request" }}
                onPromptConsumed={onPromptConsumed}
            />,
        );
        expect(await screen.findByText("First reply.")).toBeInTheDocument();

        view.rerender(
            <AssistantPanel
                orgId={ORG}
                routeId="flows.editor"
                variant="inbox"
                pendingPrompt={{ id: "prompt-2", text: "Second request" }}
                onPromptConsumed={onPromptConsumed}
            />,
        );

        expect(await screen.findByText("Second reply.")).toBeInTheDocument();
        expect(server.callsFor("POST", `/assistant/threads/${THREAD.id}/messages`)).toHaveLength(2);
        expect(onPromptConsumed).toHaveBeenCalledTimes(2);
        expect(onPromptConsumed).toHaveBeenNthCalledWith(1, "prompt-1");
        expect(onPromptConsumed).toHaveBeenNthCalledWith(2, "prompt-2");
    });
});
