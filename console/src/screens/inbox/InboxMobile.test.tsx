import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { ConversationView } from "./ConversationView";
import { InboxWorkspace, InboxWorkspaceEmpty } from "./InboxWorkspace";
import type { InstallPromptEvent } from "../../components/pwa/PwaBanners";
import { FakeServer } from "../../testing/server";

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_mobile",
            scope: "org",
            orgs: [{ id: "org_mobile", name: "Aurora Clinic", slug: "aurora", status: "active" }],
            kind: "human",
            role: "manager",
            level: "write",
            user: {
                id: "actor_mobile",
                email: "marina@example.com",
                display_name: "Marina Souza",
                organizations: [],
            },
        },
        canWrite: true,
        canAdmin: true,
    }),
}));

const ORG = "org_mobile";
const CONVERSATION = "conv_mobile";
const MOBILE_WIDTH = 320;

const DEPARTMENTS = {
    items: [
        {
            id: "dep_mobile",
            org_id: ORG,
            name: "Reception",
            description: "",
            status: "active",
            created_at: 1,
            updated_at: 1,
            version: 1,
        },
    ],
    next_cursor: null,
};

function conversation(overrides: Record<string, unknown> = {}) {
    return {
        id: CONVERSATION,
        org_id: ORG,
        agent_id: "agent_mobile",
        channel: "whatsapp",
        status: "transferred",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: "Check-up values",
        target_department_id: "dep_mobile",
        assignee_id: null,
        version: 3,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_300_000,
        last_message_at: 1_700_000_300_000,
        unread: 2,
        ...overrides,
    };
}

const PAGE = { items: [conversation()], next_cursor: null };

const MESSAGES = {
    items: [
        {
            id: "msg_mobile_1",
            org_id: ORG,
            conversation_id: CONVERSATION,
            direction: "in",
            role: "user",
            origin: "human",
            author_id: null,
            author_name: null,
            text: "What does the check-up cost?",
            attachments: null,
            turn_id: null,
            created_at: 1_700_000_060_000,
        },
    ],
    next_cursor: null,
};

function openStream(): ReadableStream<Uint8Array> {
    return new ReadableStream({ start() {} });
}

function install(conversationOverride?: Record<string, unknown>): FakeServer {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}/messages`, {
            status: 200,
            body: MESSAGES,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}/turns`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("POST", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}/read`, {
            status: 200,
            body: {
                conversation_id: CONVERSATION,
                actor_id: "actor_mobile",
                last_read_message_id: null,
                updated_at: 1,
            },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations/${CONVERSATION}`, {
            status: 200,
            body: conversationOverride ?? conversation(),
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/conversations`, {
            status: 200,
            body: PAGE,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
            status: 200,
            body: DEPARTMENTS,
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/internal-conversations`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
            status: 200,
            body: { items: [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/events`, { status: 200, stream: openStream() })
        .install();
}

function build(path: string) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox" element={<InboxWorkspace />}>
                    <Route index element={<InboxWorkspaceEmpty />} />
                    <Route path=":conversationId" element={<ConversationView />} />
                </Route>
                <Route
                    path="/orgs/:orgId/inbox/internal/line/:conversationId"
                    element={<ConversationView />}
                />
            </Routes>
        </MemoryRouter>,
    );
}

function stubViewport(width: number) {
    vi.stubGlobal("matchMedia", (query: string) => {
        const max = /max-width:\s*(\d+)px/.exec(query);
        const min = /min-width:\s*(\d+)px/.exec(query);
        const matches = max
            ? width <= Number(max[1])
            : min
              ? width >= Number(min[1])
              : false;
        return {
            matches,
            media: query,
            onchange: null,
            addEventListener: vi.fn(),
            removeEventListener: vi.fn(),
            addListener: vi.fn(),
            removeListener: vi.fn(),
            dispatchEvent: vi.fn(),
        } as unknown as MediaQueryList;
    });
}

function workspace(): HTMLElement {
    const element = document.querySelector(".poph-inbox-workspace");
    if (!(element instanceof HTMLElement)) throw new Error("workspace not rendered");
    return element;
}

function fixedPixels(value: string): number | null {
    const match = /^(-?\d+(?:\.\d+)?)px$/.exec(value);
    return match === null ? null : Number(match[1]);
}

function expectInsideViewport(root: HTMLElement, width: number): void {
    for (const node of [root, ...Array.from(root.querySelectorAll<HTMLElement>("*"))]) {
        for (const property of ["width", "minWidth"] as const) {
            const value = fixedPixels(node.style[property]);
            if (value !== null) {
                expect(value, `${node.className} ${property}`).toBeLessThanOrEqual(width);
            }
        }
    }
}

beforeEach(() => {
    window.localStorage.clear();
    stubViewport(MOBILE_WIDTH);
    vi.stubGlobal("scrollTo", vi.fn());
});

afterEach(() => {
    vi.unstubAllGlobals();
    window.localStorage.clear();
});

describe("Inbox mobile at 320", () => {
    it("renders the 56px bar and keeps the list at 320 without horizontal overflow", async () => {
        install();
        build(`/orgs/${ORG}/inbox`);

        expect(await screen.findByText("Ana Paula")).toBeInTheDocument();
        expect(screen.getByText("Aurora Clinic")).toBeInTheDocument();
        expect(document.querySelector(".poph-inbox-mobilebar")).not.toBeNull();
        expect(workspace()).toHaveAttribute("data-layout", "stacked");
        expect(workspace()).toHaveAttribute("data-has-conversation", "false");

        expectInsideViewport(workspace(), MOBILE_WIDTH);
        expect(document.querySelector(".poph-inbox-tabs")).not.toBeNull();
        expect(
            document.querySelectorAll(".poph-inbox-tab").length,
        ).toBeGreaterThanOrEqual(3);
    });

    it("opens the filters in a full-screen drawer and applies them", async () => {
        const user = userEvent.setup();
        const server = install();
        build(`/orgs/${ORG}/inbox`);

        await screen.findByText("Ana Paula");
        await user.click(screen.getByRole("button", { name: "Filters" }));

        const drawer = await screen.findByRole("dialog", { name: "Filters" });
        expect(drawer).toHaveClass("poph-inbox-filterdrawer");
        expect(
            within(drawer).getByRole("button", { name: "Apply filters" }),
        ).toBeInTheDocument();

        await user.selectOptions(within(drawer).getByLabelText("Channel"), "whatsapp");
        await user.click(within(drawer).getByRole("button", { name: "Apply filters" }));

        await waitFor(() => {
            expect(screen.queryByRole("dialog", { name: "Filters" })).toBeNull();
        });
        expect(await screen.findByText("Channel: WhatsApp")).toBeInTheDocument();
        expect(
            server
                .callsFor("GET", `/admin/v1/orgs/${ORG}/conversations`)
                .some((call) => call.url.includes("channel=whatsapp")),
        ).toBe(true);

        expectInsideViewport(workspace(), MOBILE_WIDTH);
    });

    it("uses the compact conversation header, the actions menu and the anchored composer", async () => {
        const user = userEvent.setup();
        install();
        build(`/orgs/${ORG}/inbox/${CONVERSATION}`);

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("link", { name: /Back to conversations/ })).toBeInTheDocument();
        const header = document.querySelector(".poph-conv-head");
        if (!(header instanceof HTMLElement)) throw new Error("conversation header not rendered");
        expect(within(header).queryByRole("button", { name: "Take over" })).toBeNull();
        const strip = document.querySelector(".poph-conv-strip");
        if (!(strip instanceof HTMLElement)) throw new Error("conversation strip not rendered");
        expect(within(strip).getByRole("button", { name: "Take over now" })).toBeInTheDocument();

        await user.click(within(header).getByRole("button", { name: "More actions" }));
        const menu = await screen.findByRole("menu", { name: "More actions" });
        expect(within(menu).getByRole("menuitem", { name: "Assign" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Close" })).toBeInTheDocument();
        expect(
            within(menu).getByRole("menuitem", { name: "Mark as read" }),
        ).toBeInTheDocument();

        const composer = document.querySelector(".poph-conv-composer");
        expect(composer).not.toBeNull();
        expect(composer?.closest(".poph-conv")).not.toBeNull();
        expectInsideViewport(workspace(), MOBILE_WIDTH);
    });

    it("points the back link of a personal line conversation to internals", async () => {
        install(
            conversation({
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:alice",
                assignee_id: "user:alice",
                target_department_id: null,
            }),
        );
        build(`/orgs/${ORG}/inbox/internal/line/${CONVERSATION}`);

        expect(
            await screen.findByRole("heading", { level: 1, name: "Ana Paula" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("link", { name: "Back to conversations" })).toHaveAttribute(
            "href",
            `/orgs/${ORG}/inbox/internal`,
        );
        expect(screen.getByRole("textbox", { name: "Message to the customer" })).toBeEnabled();
    });
});

describe("Inbox PWA banners", () => {
    it("shows the install banner and the compact permission strip", async () => {
        vi.stubGlobal("Notification", {
            permission: "default",
            requestPermission: vi.fn(async () => "default"),
        });
        install();
        build(`/orgs/${ORG}/inbox`);

        await screen.findByText("Ana Paula");
        const event = new Event("beforeinstallprompt", { cancelable: true }) as InstallPromptEvent;
        event.prompt = vi.fn(async () => undefined);
        event.userChoice = Promise.resolve({ outcome: "dismissed", platform: "web" });
        act(() => {
            window.dispatchEvent(event);
        });

        expect(
            await screen.findByText("Install the app on this device for quick access and alerts."),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("region", { name: "Turn on alerts?" }),
        ).toBeInTheDocument();
        expect(screen.queryByText("Queue and assignment alerts on this device.")).toBeNull();

        fireEvent.click(screen.getByRole("button", { name: "Dismiss notice" }));
        fireEvent.click(screen.getByRole("button", { name: "Not now" }));

        await waitFor(() => {
            expect(
                screen.queryByText("Install the app on this device for quick access and alerts."),
            ).toBeNull();
            expect(screen.queryByRole("region", { name: "Turn on alerts?" })).toBeNull();
        });
        expect(window.localStorage.getItem("poph-console.pwa-install-dismissed")).toBe("true");
        expect(
            window.localStorage.getItem(`poph-console.notifications.prompt.${ORG}`),
        ).not.toBeNull();
        expect(window.localStorage.getItem(`poph-console.notifications.${ORG}`)).toBeNull();
    });
});
