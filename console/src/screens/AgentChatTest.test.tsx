
import { afterAll, afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { setToken } from "../api/client";
import { setLocale } from "../i18n";
import { AgentChatTest } from "./AgentChatTest";

const ORG = "org_1";
const AGENT = "ag_1";
const BASE = `/admin/v1/orgs/${ORG}/agents/${AGENT}/test-chat`;

type Order = {
    method: string;
    path: string;
    headers: Headers;
    body: unknown;
    signal?: AbortSignal | null;
};

type RouteEntry = {
    method: string;
    path: string;
    respond: (order: Order) => Response | Promise<Response>;
};

const codificador = new TextEncoder();
let orders: Order[] = [];
let routes: RouteEntry[] = [];

function json(status: number, body: unknown): Response {
    return new Response(body === undefined ? null : JSON.stringify(body), {
        status,
        headers: { "content-type": "application/json" },
    });
}

function error(status: number, code: string, message: string, details: unknown = null): Response {
    return json(status, { code, message, details });
}

function frame(event: string, data: unknown): string {
    return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

function turn(pieces: string[], options: { opened?: boolean; signal?: AbortSignal | null } = {}): Response {
    const body = new ReadableStream<Uint8Array>({
        start(control) {
            for (const piece of pieces) control.enqueue(codificador.encode(piece));
            if (!options.opened) {
                control.close();
                return;
            }
            options.signal?.addEventListener("abort", () => {
                control.error(new DOMException("cancelled by the operator", "AbortError"));
            });
        },
    });
    return new Response(body, { status: 200, headers: { "content-type": "text/event-stream" } });
}

function conversation(id: string, partial: Record<string, unknown> = {}) {
    return {
        id,
        org_id: ORG,
        agent_id: AGENT,
        channel: "test",
        status: "open",
        summary: null,
        version: 1,
        message_count: 0,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        last_message_at: null,
        ...partial,
    };
}

function message(id: string, direction: "in" | "out", text: string, conversationId: string) {
    return {
        id,
        conversation_id: conversationId,
        direction,
        role: direction === "in" ? "user" : "assistant",
        text: text,
        attachments: [],
        turn_id: null,
        created_at: 1_700_000_000_000,
    };
}

function transcript(conv: ReturnType<typeof conversation>, messages: unknown[] = []) {
    return { conversation: { ...conv, message_count: messages.length }, messages, turns: [] };
}

const AGENT_JSON = {
    id: AGENT,
    org_id: ORG,
    name: "Beatriz",
    slug: "beatriz",
    description: "",
    status: "active",
    default_department_id: null,
    human_handoff_enabled: false,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

function serverDefault() {
    const c1 = conversation("conv_1", { message_count: 2 });
    const c2 = conversation("conv_2", { status: "transferred", version: 3 });
    const historyC1 = [
        message("m1", "in", "what is the deadline?", "conv_1"),
        message("m2", "out", "Received: the deadline is 5 business days.", "conv_1"),
    ];
    routes = [
        { method: "GET", path: `/admin/v1/orgs/${ORG}`, respond: () => json(200, { id: ORG, name: "Test Clinic" }) },
        { method: "GET", path: `/admin/v1/orgs/${ORG}/agents/${AGENT}`, respond: () => json(200, AGENT_JSON) },
        {
            method: "GET",
            path: BASE,
            respond: () => json(200, { items: [c1, c2], next_cursor: null }),
        },
        {
            method: "GET",
            path: `${BASE}/conv_1`,
            respond: () => json(200, transcript(c1, historyC1)),
        },
        {
            method: "GET",
            path: `${BASE}/conv_2`,
            respond: () =>
                json(200, transcript(c2, [message("m9", "in", "I want to talk to someone", "conv_2")])),
        },
        {
            method: "POST",
            path: `${BASE}/conv_1/messages`,
            respond: () =>
                turn([
                    frame("message", { conversation_id: "conv_1", message_id: "m3", text: "", attachments: [] }),
                    frame("inicio", { turn_id: "t1", agent_id: AGENT, conversation_id: "conv_1" }),
                    frame("texto", { delta: "Recebi: " }),
                    frame("texto", { delta: "the deadline is 5 business days." }),
                    frame("fim", {
                        turn_id: "t1",
                        state: "done",
                        reason: null,
                        text: "Received: the deadline is 5 business days.",
                        error: null,
                        input_tokens: 120,
                        output_tokens: 16,
                        timings: { total_ms: 83 },
                    }),
                ]),
        },
    ];
}

function installServer() {
    vi.stubGlobal(
        "fetch",
        vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
            const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
            const path = url.split("?")[0] ?? url;
            const method = (init?.method ?? "GET").toUpperCase();
            let body: unknown = init?.body;
            if (typeof init?.body === "string") {
                try {
                    body = JSON.parse(init.body);
                } catch {
                    body = init.body;
                }
            }
            const order: Order = {
                method,
                path: path,
                headers: new Headers(init?.headers),
                body,
                signal: init?.signal,
            };
            orders.push(order);
            const route = routes.find((candidate) => candidate.method === method && candidate.path === path);
            if (!route) throw new Error(`no fake route for ${method} ${url}`);
            return route.respond(order);
        }),
    );
}

function calls(method: string, path: string): Order[] {
    return orders.filter((order) => order.method === method && order.path === path);
}

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/test-chat`]}>
            <GuardChangesProvider>
                <Routes>
                    <Route path="/orgs/:orgId/agents/:agentId/test-chat" element={<AgentChatTest />} />
                    <Route path="/orgs/:orgId/agents" element={<div>Agents screen</div>} />
                </Routes>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

function conversationItem(id: string): HTMLElement {
    return within(screen.getByRole("list", { name: "Conversations" })).getByText(id).closest("button") as HTMLElement;
}

function fieldMessage() {
    return screen.getByRole("textbox", { name: "Customer message" });
}

beforeEach(() => {
    orders = [];
    window.sessionStorage.clear();
    serverDefault();
    installServer();
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("lista e conversa", () => {
    it("lists the conversations, opens the most recent one and shows the history", async () => {
        build();

        expect(await screen.findByText("what is the deadline?")).toBeInTheDocument();
        expect(screen.getByText("Received: the deadline is 5 business days.")).toBeInTheDocument();
        expect(screen.getByRole("list", { name: "Conversations" })).toBeInTheDocument();
        expect(screen.getAllByText("Active").length).toBeGreaterThan(0);
        expect(screen.getAllByText("Transferred").length).toBeGreaterThan(0);
    });

    it("a new conversation is created with fresh memory and opens empty", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        routes.push({
            method: "POST",
            path: BASE,
            respond: () => json(201, conversation("conv_novo")),
        });
        routes.push({
            method: "GET",
            path: `${BASE}/conv_novo`,
            respond: () => json(200, transcript(conversation("conv_novo"), [])),
        });

        await user.click(screen.getAllByRole("button", { name: "New conversation" })[0]!);

        expect(await screen.findByText("This conversation has no messages yet. Write the first one below.")).toBeInTheDocument();
        expect(calls("POST", BASE)).toHaveLength(1);
    });
});

describe("envio e streaming", () => {
    it("sends with Enter, shows the text arriving in order and closes with the end of the turn", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        await user.click(fieldMessage());
        await user.type(fieldMessage(), "what is the delivery deadline?{Enter}");

        await waitFor(() => expect(screen.getByText("Turn completed · input 120 tokens · output 16 tokens · 83 ms")).toBeInTheDocument());
        const send = calls("POST", `${BASE}/conv_1/messages`)[0]!;
        expect(send.body).toBeInstanceOf(FormData);
        expect((send.body as FormData).get("text")).toBe("what is the delivery deadline?");
        expect(fieldMessage()).toHaveValue("");
    });

    it("sends the file in the FormData as `file`, with no text when the field is empty", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        const file = new File(["%PDF-1.4"], "procedimento.pdf", { type: "application/pdf" });
        const selector = document.getElementById("chat-teste-arquivos") as HTMLInputElement;
        await user.upload(selector, file);
        expect(screen.getByRole("button", { name: "Remove procedimento.pdf from the message" })).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Send" }));

        await waitFor(() => expect(calls("POST", `${BASE}/conv_1/messages`)).toHaveLength(1));
        const body = calls("POST", `${BASE}/conv_1/messages`)[0]!.body as FormData;
        const sent = body.get("file") as File;
        expect(sent.name).toBe("procedimento.pdf");
        expect(body.get("text")).toBeNull();
    });

    it("refuses a send with no text and no file, without calling the API", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        await user.click(screen.getByRole("button", { name: "Send" }));

        expect(await screen.findByText("Write a message or attach a file.")).toBeInTheDocument();
        expect(calls("POST", `${BASE}/conv_1/messages`)).toHaveLength(0);
    });

    it("a file above 16 MB is refused on the field, without calling the API", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        const large = new File(["x"], "huge.pdf", { type: "application/pdf" });
        Object.defineProperty(large, "size", { value: 17 * 1024 * 1024 });
        const selector = document.getElementById("chat-teste-arquivos") as HTMLInputElement;
        await user.upload(selector, large);

        expect(await screen.findByText(/huge\.pdf is 17\.0 MB: the limit is 16 MB/)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Remove huge.pdf from the message" })).toBeNull();
        expect(calls("POST", `${BASE}/conv_1/messages`)).toHaveLength(0);
    });

    it("409 explains that a turn is already running and returns the typed text", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");
        routes.unshift({
            method: "POST",
            path: `${BASE}/conv_1/messages`,
            respond: () =>
                error(409, "turn_in_progress", "this conversation already has a turn in progress"),
        });

        await user.type(fieldMessage(), "segunda aba");
        await user.click(screen.getByRole("button", { name: "Send" }));

        expect(await screen.findByText("This conversation already has a response in progress")).toBeInTheDocument();
        expect(fieldMessage()).toHaveValue("segunda aba");
    });

    it("503 explains that the turn is not enabled and does not save the message", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");
        routes.unshift({
            method: "POST",
            path: `${BASE}/conv_1/messages`,
            respond: () => error(503, "turn_unavailable", "the turn is not enabled on this server"),
        });

        await user.type(fieldMessage(), "oi");
        await user.click(screen.getByRole("button", { name: "Send" }));

        expect(await screen.findByText("The turn is not enabled on this server")).toBeInTheDocument();
        expect(screen.getByText(/Your message was not recorded/)).toBeInTheDocument();
        expect(fieldMessage()).toHaveValue("oi");
    });

    it("400 with details.field = file appears on the file field", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");
        routes.unshift({
            method: "POST",
            path: `${BASE}/conv_1/messages`,
            respond: () =>
                error(400, "validation_error", "the file is not an accepted type", { field: "file" }),
        });

        const file = new File(["x"], "contract.docx", {
            type: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        });
        const selector = document.getElementById("chat-teste-arquivos") as HTMLInputElement;
        await user.upload(selector, file);
        await user.click(screen.getByRole("button", { name: "Send" }));

        expect(await screen.findByRole("alert")).toHaveTextContent("the file is not an accepted type");
        expect(screen.getByRole("button", { name: "Remove contract.docx from the message" })).toBeInTheDocument();
    });
});

describe("streaming, cancelamento e troca de conversa", () => {
    it("cancelar aborta o turno, avisa e volta a aceitar mensagem", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");
        routes.unshift({
            method: "POST",
            path: `${BASE}/conv_1/messages`,
            respond: (order) =>
                turn(
                    [
                        frame("message", { conversation_id: "conv_1", message_id: "m3", text: "segure", attachments: [] }),
                        frame("texto", { delta: "LIVE-CHUNK" }),
                    ],
                    { opened: true, signal: order.signal },
                ),
        });

        await user.type(fieldMessage(), "segure{Enter}");
        expect(await screen.findByText(/LIVE-CHUNK/)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Cancel the running turn" }));

        expect(await screen.findByText("Turn cancelled")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
        expect(fieldMessage()).not.toBeDisabled();
    });

    it("switching conversation in the middle of the turn does not mix the two", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");
        routes.unshift({
            method: "POST",
            path: `${BASE}/conv_1/messages`,
            respond: (order) =>
                turn(
                    [
                        frame("message", { conversation_id: "conv_1", message_id: "m3", text: "segure", attachments: [] }),
                        frame("texto", { delta: "TEXT-OF-CONVERSATION-ONE" }),
                    ],
                    { opened: true, signal: order.signal },
                ),
        });

        await user.type(fieldMessage(), "segure{Enter}");
        expect(await screen.findByText(/TEXT-OF-CONVERSATION-ONE/)).toBeInTheDocument();

        await user.click(conversationItem("conv_2"));

        expect(await screen.findByText("I want to talk to someone")).toBeInTheDocument();
        expect(screen.queryByText(/TEXT-OF-CONVERSATION-ONE/)).toBeNull();
        expect(screen.queryByText("segure")).toBeNull();
        expect(calls("GET", `${BASE}/conv_2`).length).toBeGreaterThan(0);
    });
});

describe("conversa transferida", () => {
    it("blocks the send and reopens with the If-Match of the version read", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        await user.click(conversationItem("conv_2"));
        expect(await screen.findByText("Conversation transferred to a person")).toBeInTheDocument();
        expect(fieldMessage()).toBeDisabled();

        routes.unshift({
            method: "POST",
            path: `${BASE}/conv_2/reopen`,
            respond: () => json(200, conversation("conv_2", { status: "open", version: 4 })),
        });
        routes.unshift({
            method: "GET",
            path: `${BASE}/conv_2`,
            respond: () => json(200, transcript(conversation("conv_2", { status: "open", version: 4 }), [])),
        });

        await user.click(screen.getByRole("button", { name: "Reopen AI service in this conversation" }));

        await waitFor(() => expect(screen.queryByText("Conversation transferred to a person")).toBeNull());
        const reopen = calls("POST", `${BASE}/conv_2/reopen`)[0]!;
        expect(reopen.headers.get("if-match")).toBe("3");
        expect(fieldMessage()).not.toBeDisabled();
    });

    it("412 on reopen re-reads the conversation, shows the warning and uses the new version on the next attempt", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");
        await user.click(conversationItem("conv_2"));
        await screen.findByText("Conversation transferred to a person");

        let attempts = 0;
        routes.unshift({
            method: "POST",
            path: `${BASE}/conv_2/reopen`,
            respond: () => {
                attempts += 1;
                if (attempts === 1) {
                    return error(412, "version_conflict", "outdated version", {
                        expected_version: 3,
                        current_version: 5,
                    });
                }
                return json(200, conversation("conv_2", { status: "open", version: 6 }));
            },
        });
        routes.unshift({
            method: "GET",
            path: `${BASE}/conv_2`,
            respond: () =>
                json(200, transcript(conversation("conv_2", { status: "transferred", version: 5 }), [])),
        });

        await user.click(screen.getByRole("button", { name: "Reopen AI service in this conversation" }));
        expect(await screen.findByText("The conversation changed elsewhere")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Reopen AI service in this conversation" })).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Reopen AI service in this conversation" }));
        await waitFor(() => expect(calls("POST", `${BASE}/conv_2/reopen`)).toHaveLength(2));
        expect(calls("POST", `${BASE}/conv_2/reopen`)[1]!.headers.get("if-match")).toBe("5");
    });
});

describe("estados", () => {
    it("an assistant read failure shows the error with try again", async () => {
        routes = routes.map((route) =>
            route.path === `/admin/v1/orgs/${ORG}/agents/${AGENT}`
                ? { ...route, respond: () => error(500, "internal", "the server did not answer") }
                : route,
        );
        build();

        expect(await screen.findByText("Could not load the test chat")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
    });
});

const PNG = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10]);
const PDF = new TextEncoder().encode("%PDF-1.4 teste");

function content(bytes: Uint8Array, mime: string, layout: string): Response {
    return new Response(bytes.buffer as ArrayBuffer, {
        status: 200,
        headers: { "content-type": mime, "content-disposition": layout },
    });
}

const ATTACHMENT_IMAGE = {
    id: "anx_img",
    name: "report.png",
    mime: "image/png",
    size_bytes: PNG.length,
    sha256: "a".repeat(64),
    extraction_status: "ok",
    has_text: false,
};
const ATTACHMENT_PDF = {
    id: "anx_pdf",
    name: "procedimento.pdf",
    mime: "application/pdf",
    size_bytes: PDF.length,
    sha256: "b".repeat(64),
    extraction_status: "ok",
    has_text: true,
};
const ATTACHMENT_AGENT = {
    id: "anx_ag",
    name: "tabela.xlsx",
    mime: "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
    size_bytes: 2048,
    sha256: "c".repeat(64),
    extraction_status: "ok",
    has_text: false,
};

const REPORT_PATH = `${BASE}/conv_1/messages/m1/attachments/anx_img/content`;
const PDF_PATH = `${BASE}/conv_1/messages/m1/attachments/anx_pdf/content`;

describe("arquivos do cliente: ver e baixar (HR-46c)", () => {
    let reportResponse: () => Response | Promise<Response>;
    let createdUrls: string[];
    let releasedUrls: string[];
    let clicks: { download: string; href: string }[];
    const createOriginal = URL.createObjectURL;
    const releaseOriginal = URL.revokeObjectURL;

    beforeEach(() => {
        createdUrls = [];
        releasedUrls = [];
        clicks = [];
        reportResponse = () => content(PNG, "image/png", 'inline; filename="report.png"');

        let counter = 0;
        URL.createObjectURL = vi.fn(() => {
            counter += 1;
            const url = `blob:teste/${counter}`;
            createdUrls.push(url);
            return url;
        });
        URL.revokeObjectURL = vi.fn((url: string) => {
            releasedUrls.push(url);
        });
        vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
            clicks.push({ download: this.download, href: this.href });
        });

        routes = routes.map((route) =>
            route.method === "GET" && route.path === `${BASE}/conv_1`
                ? {
                      ...route,
                      respond: () =>
                          json(
                              200,
                              transcript(conversation("conv_1", { message_count: 2 }), [
                                  {
                                      ...message("m1", "in", "segue o laudo e o procedimento", "conv_1"),
                                      attachments: [ATTACHMENT_IMAGE, ATTACHMENT_PDF],
                                  },
                                  {
                                      ...message("m2", "out", "Recebi os dois.", "conv_1"),
                                      attachments: [ATTACHMENT_AGENT],
                                  },
                              ]),
                          ),
                  }
                : route,
        );
        routes.push(
            {
                method: "GET",
                path: REPORT_PATH,
                respond: () => reportResponse(),
            },
            {
                method: "GET",
                path: PDF_PATH,
                respond: () =>
                    content(
                        PDF,
                        "application/pdf",
                        "attachment; filename=\"procedimento.pdf\"; filename*=UTF-8''Procedimento%20de%20entrega%20(v2).pdf",
                    ),
            },
        );
    });

    afterEach(() => {
        setToken(null);
        vi.restoreAllMocks();
    });

    afterAll(() => {
        URL.createObjectURL = createOriginal;
        URL.revokeObjectURL = releaseOriginal;
    });

    it("View opens the image in data:, fetches with the session token and offers no action on the assistant attachment", async () => {
        setToken("token_da_sessao");
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "View report.png" }));
        const image = await screen.findByRole("img", { name: "Image sent by the customer: report.png" });
        expect(image.getAttribute("src")).toMatch(/^data:image\/png;base64,iVBORw0KGgo=$/);

        const order = calls("GET", REPORT_PATH)[0]!;
        expect(order.headers.get("authorization")).toBe("Bearer token_da_sessao");

        expect(screen.queryByRole("button", { name: "View procedimento.pdf" })).not.toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Download procedimento.pdf" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Download tabela.xlsx" })).not.toBeInTheDocument();
        expect(createdUrls).toHaveLength(0);
    });

    it("Download PDF uses the Content-Disposition name and releases the download URL afterwards", async () => {
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "Download procedimento.pdf" }));
        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(clicks[0]!.download).toBe("Procedimento de entrega (v2).pdf");
        expect(clicks[0]!.href).toBe("blob:teste/1");
        expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
        expect(releasedUrls).toHaveLength(0);
    });

    it("404 shows the reason with Try again, without taking the conversation down", async () => {
        reportResponse = () => error(404, "not_found", "the content of this file is not available");
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "Download report.png" }));
        expect(await screen.findByText("the content of this file is not available")).toBeInTheDocument();
        expect(screen.getByText("segue o laudo e o procedimento")).toBeInTheDocument();

        reportResponse = () => content(PNG, "image/png", 'attachment; filename="report.png"');
        await user.click(screen.getByRole("button", { name: "Try again: download report.png" }));
        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(clicks[0]!.download).toBe("report.png");
        expect(screen.queryByText("the content of this file is not available")).not.toBeInTheDocument();
    });

    it("403 from another org appears in the preview with Try again", async () => {
        reportResponse = () => error(403, "forbidden", "this token is from another org");
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "View report.png" }));
        expect(await screen.findByText("this token is from another org")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Try again" })).toBeInTheDocument();
    });

    it("Esc closes the preview and returns the focus to the View button", async () => {
        const user = userEvent.setup();
        build();

        const buttonView = await screen.findByRole("button", { name: "View report.png" });
        await user.click(buttonView);
        await screen.findByRole("img", { name: "Image sent by the customer: report.png" });

        await user.keyboard("{Escape}");
        await waitFor(() =>
            expect(screen.queryByRole("img", { name: "Image sent by the customer: report.png" })).not.toBeInTheDocument(),
        );
        await waitFor(() => expect(buttonView).toHaveFocus());
    });

    it("the preview opens as a window (dialog) with the file name and the image inside it", async () => {
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "View report.png" }));
        const dialog = await screen.findByRole("dialog", { name: "Image: report.png" });
        expect(within(dialog).getByRole("img", { name: "Image sent by the customer: report.png" })).toBeInTheDocument();
    });

    it("a response arriving after closing the preview does not reopen the image", async () => {
        let release: () => void = () => undefined;
        reportResponse = () =>
            new Promise<Response>((resolver) => {
                release = () => resolver(content(PNG, "image/png", 'inline; filename="report.png"'));
            });
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "View report.png" }));
        expect(await screen.findByText("Loading the image…")).toBeInTheDocument();
        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByText("Loading the image…")).not.toBeInTheDocument());

        release();
        await new Promise((resolver) => setTimeout(resolver, 30));
        expect(screen.queryByRole("img", { name: "Image sent by the customer: report.png" })).not.toBeInTheDocument();
    });

    it("switching conversation closes the preview and releases the pending download URL", async () => {
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "Download report.png" }));
        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(releasedUrls).toHaveLength(0);

        await user.click(conversationItem("conv_2"));
        await waitFor(() => expect(releasedUrls).toContain("blob:teste/1"));
    });

    it("sair da tela solta as URLs de download pendentes", async () => {
        const user = userEvent.setup();
        const { unmount } = build();

        await user.click(await screen.findByRole("button", { name: "Download report.png" }));
        await waitFor(() => expect(clicks).toHaveLength(1));
        unmount();
        expect(releasedUrls).toContain("blob:teste/1");
    });
});

describe("files the assistant sent in the turn (HR-46e)", () => {
    const AGENT_PDF_PATH = `/admin/v1/orgs/${ORG}/agents/${AGENT}/files/arq_pdf/content`;
    const AGENT_PNG_PATH = `/admin/v1/orgs/${ORG}/agents/${AGENT}/files/arq_png/content`;
    const PATH_ONLY_AGENT = `/admin/v1/orgs/${ORG}/agents/${AGENT}/files/arq_none/content`;

    const send = (id: string, file: string, name: string, mime: string, state: string, turn: string) => ({
        id,
        turn_id: turn,
        seq: 1,
        file_id: file,
        name: name,
        mime,
        size_bytes: 568,
        sha256: "c2b07337",
        state: state,
        created_at: 1_700_000_000_000,
    });

    const SEND_PDF = send("env_pdf", "arq_pdf", "Services catalog.pdf", "application/pdf", "sent", "t_ag");
    const SEND_PNG = send("env_png", "arq_png", "table.png", "image/png", "sent", "t_ag");
    const SEND_ONLY = send("env_none", "arq_none", "Report.pdf", "application/pdf", "failed", "t_none");

    const turn = (id: string, files: unknown[], partial: Record<string, unknown> = {}) => ({
        id,
        state: "done",
        jev: null,
        retrieved: [],
        tools: files.length > 0 ? ["enviar_arquivo"] : [],
        timings: { total_ms: 80 },
        input_tokens: 120,
        output_tokens: 16,
        cost_micros: 0,
        error: null,
        files_out: files,
        started_at: 1_699_999_999_000,
        finished_at: 1_699_999_999_100,
        ...partial,
    });

    let pdfResponse: () => Response | Promise<Response>;
    let createdUrls: string[];
    let releasedUrls: string[];
    let clicks: { download: string; href: string }[];
    const createOriginal = URL.createObjectURL;
    const releaseOriginal = URL.revokeObjectURL;

    function respondHistory(turns: unknown[], messages: unknown[]) {
        routes = routes.map((route) =>
            route.method === "GET" && route.path === `${BASE}/conv_1`
                ? {
                      ...route,
                      respond: () =>
                          json(200, {
                              conversation: conversation("conv_1", { message_count: messages.length }),
                              messages,
                              turns,
                          }),
                  }
                : route,
        );
    }

    const messagesDefault = () => [
        message("m1", "in", "send the catalog and the table", "conv_1"),
        { ...message("m2", "out", "I sent the files.", "conv_1"), turn_id: "t_ag" },
    ];

    beforeEach(() => {
        createdUrls = [];
        releasedUrls = [];
        clicks = [];
        pdfResponse = () =>
            content(
                PDF,
                "application/pdf",
                "attachment; filename=\"Catalog.pdf\"; filename*=UTF-8''Services%20catalog.pdf",
            );

        let counter = 0;
        URL.createObjectURL = vi.fn(() => {
            counter += 1;
            const url = `blob:teste/${counter}`;
            createdUrls.push(url);
            return url;
        });
        URL.revokeObjectURL = vi.fn((url: string) => {
            releasedUrls.push(url);
        });
        vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(function (this: HTMLAnchorElement) {
            clicks.push({ download: this.download, href: this.href });
        });

        respondHistory(
            [turn("t_ag", [SEND_PDF, SEND_PNG]), turn("t_none", [SEND_ONLY], { started_at: 1_700_000_001_000 })],
            messagesDefault(),
        );
        routes.push(
            { method: "GET", path: AGENT_PDF_PATH, respond: () => pdfResponse() },
            {
                method: "GET",
                path: AGENT_PNG_PATH,
                respond: () => content(PNG, "image/png", 'inline; filename="table.png"'),
            },
            {
                method: "GET",
                path: PATH_ONLY_AGENT,
                respond: () => content(PDF, "application/pdf", 'attachment; filename="Report.pdf"'),
            },
        );
    });

    afterEach(() => {
        setToken(null);
        vi.restoreAllMocks();
    });

    afterAll(() => {
        URL.createObjectURL = createOriginal;
        URL.revokeObjectURL = releaseOriginal;
    });

    it("shows the files in the assistant turn and downloads from the library, with the token and the header name", async () => {
        setToken("token_da_sessao");
        const user = userEvent.setup();
        build();

        const lists = await screen.findAllByRole("list", { name: "Files sent by the assistant" });
        expect(lists).toHaveLength(2);
        expect(within(lists[0]!).getAllByText("sent")).toHaveLength(2);
        expect(within(lists[1]!).getByText("failed to send")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Download Services catalog.pdf" }));
        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(clicks[0]!.download).toBe("Services catalog.pdf");

        const order = calls("GET", AGENT_PDF_PATH)[0]!;
        expect(order.headers.get("authorization")).toBe("Bearer token_da_sessao");
        expect(screen.queryByRole("button", { name: "View Services catalog.pdf" })).not.toBeInTheDocument();
        expect(screen.getByRole("button", { name: "View table.png" })).toBeInTheDocument();
    });

    it("an image sent by the assistant opens the preview with the sender text", async () => {
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "View table.png" }));
        const image = await screen.findByRole("img", { name: "Image sent by the assistant: table.png" });
        expect(image.getAttribute("src")).toMatch(/^data:image\/png;base64,iVBORw0KGgo=$/);
        expect(calls("GET", AGENT_PNG_PATH)).toHaveLength(1);
    });

    it("a failed send appears labeled, without hiding the download, in a turn with no assistant text", async () => {
        const user = userEvent.setup();
        build();

        expect(await screen.findByText("failed to send")).toBeInTheDocument();
        expect(screen.getByText("The turn ended without response text.")).toBeInTheDocument();
        const download = screen.getByRole("button", { name: "Download Report.pdf" });
        expect(download).toBeEnabled();

        await user.click(download);
        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(clicks[0]!.download).toBe("Report.pdf");
    });

    it("a turn with no files shows no file list", async () => {
        respondHistory([turn("t_ag", [])], messagesDefault());
        build();

        expect(await screen.findByText("I sent the files.")).toBeInTheDocument();
        expect(screen.queryByRole("list", { name: "Files sent by the assistant" })).not.toBeInTheDocument();
    });

    it("404 on the assistant file download shows the reason with Try again, without taking the conversation down", async () => {
        pdfResponse = () => error(404, "not_found", "the content of this file is not available");
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "Download Services catalog.pdf" }));
        expect(await screen.findByText("the content of this file is not available")).toBeInTheDocument();
        expect(screen.getByText("I sent the files.")).toBeInTheDocument();

        pdfResponse = () =>
            content(PDF, "application/pdf", 'attachment; filename="Catalog.pdf"');
        await user.click(screen.getByRole("button", { name: "Try again: download Services catalog.pdf" }));
        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(screen.queryByText("the content of this file is not available")).not.toBeInTheDocument();
    });

    it("trocar de conversa solta a URL do download do arquivo do assistente", async () => {
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "Download Services catalog.pdf" }));
        await waitFor(() => expect(clicks).toHaveLength(1));
        expect(releasedUrls).toHaveLength(0);

        await user.click(conversationItem("conv_2"));
        await waitFor(() => expect(releasedUrls).toContain("blob:teste/1"));
    });
});

describe("test chat labels", () => {
    it("the list, the conversation and the send are translated", async () => {
        const user = userEvent.setup();
        build();

        expect(await screen.findByText("what is the deadline?")).toBeInTheDocument();
        expect(screen.getByRole("list", { name: "Conversations" })).toBeInTheDocument();
        expect(screen.getAllByText("Active").length).toBeGreaterThan(0);
        expect(screen.getAllByText("Transferred").length).toBeGreaterThan(0);
        expect(screen.getByRole("button", { name: "New conversation" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Refresh" })).toBeInTheDocument();
        expect(screen.getByRole("textbox", { name: "Customer message" })).toBeInTheDocument();
        expect(screen.getByText("Attach files")).toBeInTheDocument();

        await user.type(screen.getByRole("textbox", { name: "Customer message" }), "prazo?{Enter}");

        await waitFor(() =>
            expect(
                screen.getByText("Turn completed · input 120 tokens · output 16 tokens · 83 ms"),
            ).toBeInTheDocument(),
        );
    });

    it("the local validation and the large file answer", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        await user.click(screen.getByRole("button", { name: "Send" }));
        expect(await screen.findByText("Write a message or attach a file.")).toBeInTheDocument();

        const large = new File(["x"], "huge.pdf", { type: "application/pdf" });
        Object.defineProperty(large, "size", { value: 17 * 1024 * 1024 });
        const selector = document.getElementById("chat-teste-arquivos") as HTMLInputElement;
        await user.upload(selector, large);

        expect(await screen.findByText(/huge\.pdf is 17\.0 MB: the limit is 16 MB/)).toBeInTheDocument();
    });

    it("the transferred conversation and the empty state appear", async () => {
        const user = userEvent.setup();
        build();
        await screen.findByText("what is the deadline?");

        await user.click(within(screen.getByRole("list", { name: "Conversations" })).getByText("conv_2").closest("button") as HTMLElement);

        expect(await screen.findByText("Conversation transferred to a person")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Reopen AI service in this conversation" })).toBeInTheDocument();
    });

    it("switching to English rewrites the open conversation without reloading", async () => {
        build();
        await screen.findByText("what is the deadline?");
        expect(screen.getByRole("button", { name: "New conversation" })).toBeInTheDocument();
        expect(screen.getByRole("textbox", { name: "Customer message" })).toBeInTheDocument();

        act(() => setLocale("en-US"));

        expect(screen.getByRole("button", { name: "New conversation" })).toBeInTheDocument();
        expect(screen.getByRole("textbox", { name: "Customer message" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Send" })).toBeInTheDocument();
    });
});
