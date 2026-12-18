import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { clearAgentAvatarCache } from "../../api/agentAvatars";
import type { Agent } from "../../api/agents";
import { setToken } from "../../api/client";
import { FakeServer } from "../../testing/server";
import type { Integration } from "../../api/integrations";
import type { TestConversation } from "../../api/testChat";
import { setLocale } from "../../i18n";
import { AssistantCard } from "./AssistantCard";
import { assistantHealth } from "./assistantHealth";

const ORG = "org_1";
const NOW = 1_700_000_000_000;

function agent(overrides: Partial<Agent> = {}): Agent {
    return {
        id: "ag_1",
        org_id: ORG,
        name: "Bia",
        slug: "bia",
        description: "Answers questions and books meetings",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        version: 1,
        created_at: NOW,
        updated_at: NOW,
        ...overrides,
    };
}

function integration(overrides: Partial<Integration> = {}): Integration {
    return {
        id: "int_1",
        agent_id: "ag_1",
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: false,
        configuration: null,
        ...overrides,
    };
}

function test(overrides: Partial<TestConversation> = {}): TestConversation {
    return {
        id: "tc_1",
        org_id: ORG,
        agent_id: "ag_1",
        channel: "test",
        status: "open",
        summary: null,
        version: 1,
        message_count: 1,
        created_at: NOW,
        updated_at: NOW - 4 * 60_000,
        last_message_at: NOW - 4 * 60_000,
        ...overrides,
    };
}

function LocationProbe() {
    const location = useLocation();
    return <span data-testid="path">{location.pathname}</span>;
}

type CardOptions = {
    agent?: Agent;
    integrations?: Integration[];
    tests?: TestConversation[];
    liveCount?: number | null;
    liveLoading?: boolean;
};

function renderCard(options: CardOptions = {}) {
    const cardAgent = options.agent ?? agent();
    const health = assistantHealth(
        cardAgent,
        options.integrations ?? [integration()],
        options.tests ?? [test()],
    );
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}`]}>
            <Routes>
                <Route
                    path="/orgs/:orgId"
                    element={
                        <AssistantCard
                            orgId={ORG}
                            agent={cardAgent}
                            health={health}
                            liveCount={
                                options.liveCount === undefined ? 5 : options.liveCount
                            }
                            liveLoading={options.liveLoading ?? false}
                        />
                    }
                />
                <Route
                    path="/orgs/:orgId/agents/:agentId/instructions"
                    element={<div>Instructions page</div>}
                />
                <Route
                    path="/orgs/:orgId/agents/:agentId/test-chat"
                    element={<div>Test chat page</div>}
                />
                <Route path="/orgs/:orgId/channels" element={<div>Channels page</div>} />
            </Routes>
            <LocationProbe />
        </MemoryRouter>,
    );
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    setLocale("en-US");
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:agent-${++objectUrlSequence}`);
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
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    setLocale("en-US");
    clearAgentAvatarCache();
    setToken(null);
    vi.unstubAllGlobals();
});

describe("AssistantCard", () => {
    it("leads with the live state and never mixes the live count with the last test", () => {
        renderCard();

        expect(screen.getByText("Live")).toBeVisible();
        expect(screen.getByText("WhatsApp")).toBeVisible();
        expect(screen.getByText(/conversations right now/)).toBeVisible();
        expect(screen.getByText(/^Last test /)).toBeVisible();
        expect(screen.queryByText(/active conversations/)).toBeNull();
    });

    it("points the whole card at Instructions and describes it with the state and detail", () => {
        renderCard();

        const name = screen.getByRole("link", { name: "Bia" });
        expect(name).toHaveAttribute(
            "href",
            `/orgs/${ORG}/agents/ag_1/instructions`,
        );

        const describedBy = name.getAttribute("aria-describedby") ?? "";
        const ids = describedBy.split(" ").filter(Boolean);
        expect(ids).toHaveLength(2);
        for (const id of ids) {
            expect(document.getElementById(id)).not.toBeNull();
        }
        expect(document.getElementById(ids[0]!)?.textContent).toContain("Live");
        expect(document.getElementById(ids[1]!)?.textContent).toContain(
            "5 conversations right now",
        );
    });

    it("shows a connect fix and a warning state when the assistant has no channel", async () => {
        const user = userEvent.setup();
        renderCard({ integrations: [], tests: [], liveCount: 0 });

        expect(screen.getByText("No channel")).toBeVisible();
        expect(screen.getByText("Not talking to customers yet.")).toBeVisible();
        const fix = screen.getByRole("link", { name: /Connect a channel/ });
        expect(fix).toHaveAttribute("href", `/orgs/${ORG}/channels`);

        await user.click(fix);
        expect(await screen.findByText("Channels page")).toBeVisible();
    });

    it("marks a disconnected channel as an error and offers a reconnect fix", async () => {
        const user = userEvent.setup();
        renderCard({
            integrations: [integration({ connection_state: "disconnected" })],
            tests: [],
        });

        expect(screen.getByText("Disconnected")).toBeVisible();
        expect(screen.getByText("Gets no messages until it is reconnected.")).toBeVisible();
        expect(screen.getByTitle("WhatsApp disconnected")).toBeVisible();

        const fix = screen.getByRole("link", { name: /Reconnect WhatsApp/ });
        expect(fix).toHaveAttribute("href", `/orgs/${ORG}/channels`);

        await user.click(fix);
        expect(await screen.findByText("Channels page")).toBeVisible();
    });

    it("flags a disconnected channel while staying live when another channel is connected", () => {
        renderCard({
            integrations: [
                integration({ id: "int_site", kind: "site" }),
                integration({ id: "int_wa", connection_state: "disconnected" }),
            ],
        });

        expect(screen.getByText("Live")).toBeVisible();
        const flagged = screen.getByTitle("WhatsApp disconnected");
        expect(flagged).toHaveClass("poph-hm-agent__chip--alert");
        expect(flagged.className).not.toContain("--success");
        expect(screen.getByText("Site").closest(".poph-hm-agent__chip")).not.toHaveClass(
            "poph-hm-agent__chip--alert",
        );
        expect(screen.getByRole("link", { name: /Reconnect WhatsApp/ })).toBeVisible();
    });

    it("reads Paused, the same word as the assistant header, for an inactive assistant", () => {
        renderCard({ agent: agent({ status: "inactive" }), tests: [] });

        expect(screen.getByText("Paused")).toBeVisible();
        expect(screen.getByText("Won't answer customers while paused.")).toBeVisible();
        expect(screen.queryByRole("link", { name: /Connect|Reconnect/ })).toBeNull();
        expect(screen.getByText("Not tested yet")).toBeVisible();
    });

    it("reads Archived for an archived assistant", () => {
        renderCard({ agent: agent({ status: "archived" }), tests: [] });

        expect(screen.getByText("Archived")).toBeVisible();
        expect(screen.getByText("Out of service.")).toBeVisible();
    });

    it("opens the test chat from the Test control", async () => {
        const user = userEvent.setup();
        renderCard();

        await user.click(screen.getByRole("link", { name: /Test$/ }));

        expect(await screen.findByText("Test chat page")).toBeVisible();
        expect(screen.getByTestId("path")).toHaveTextContent(
            `/orgs/${ORG}/agents/ag_1/test-chat`,
        );
    });

    it("opens Instructions when the name link is activated", async () => {
        const user = userEvent.setup();
        renderCard();

        await user.click(screen.getByRole("link", { name: "Bia" }));

        expect(await screen.findByText("Instructions page")).toBeVisible();
    });

    it("keeps the footer controls outside the card link", () => {
        renderCard({
            integrations: [integration({ connection_state: "disconnected" })],
        });

        const cardLink = screen.getByRole("link", { name: "Bia" });
        const fix = screen.getByRole("link", { name: /Reconnect WhatsApp/ });
        const testLink = screen.getByRole("link", { name: /Test$/ });

        expect(cardLink).not.toContainElement(fix);
        expect(cardLink).not.toContainElement(testLink);
    });

    it("tabs through name, fix and Test with focus rings", async () => {
        const user = userEvent.setup();
        renderCard({
            integrations: [integration({ connection_state: "disconnected" })],
        });

        await user.tab();
        expect(screen.getByRole("link", { name: "Bia" })).toHaveFocus();

        await user.tab();
        expect(screen.getByRole("link", { name: /Reconnect WhatsApp/ })).toHaveFocus();

        await user.tab();
        expect(screen.getByRole("link", { name: /Test$/ })).toHaveFocus();
    });

    it("renders zero conversations, nothing or a skeleton depending on the snapshot", () => {
        const { unmount } = renderCard({ liveCount: 0 });
        expect(screen.getByText("No conversations right now")).toBeVisible();
        unmount();

        const second = renderCard({ liveCount: null });
        const detail = second.container.querySelector(".poph-hm-agent__meta");
        expect(detail?.textContent).toBe("");
        second.unmount();

        const third = renderCard({ liveLoading: true });
        expect(
            third.container.querySelector('.poph-hm-agent__meta [class*="sofa-skeleton"]'),
        ).not.toBeNull();
    });

    it("shows the custom assistant photo with the chosen ring", async () => {
        new FakeServer()
            .respond("GET", "/agents/ag_1/avatar", {
                status: 200,
                text: "agent-image-bytes",
                headers: {
                    "content-type": "image/png",
                    "cache-control": "private, max-age=60",
                    etag: '"ver_1"',
                },
            })
            .install();
        const { container } = renderCard({
            agent: agent({ avatar_version: "ver_1", avatar_border_color: "rose" }),
        });

        await waitFor(() => {
            expect(container.querySelector(".poph-hm-agent__avatar img")).not.toBeNull();
        });
        const avatar = container.querySelector(".poph-hm-agent__avatar") as HTMLElement;
        expect(avatar.querySelector("img")?.getAttribute("src")).toMatch(/^blob:/);
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-rose)",
        );
    });

    it("falls back to initials with the default blue ring without a photo", () => {
        const server = new FakeServer().install();
        const { container } = renderCard();

        const avatar = container.querySelector(".poph-hm-agent__avatar") as HTMLElement;
        expect(avatar.querySelector("img")).toBeNull();
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-blue)",
        );
        expect(server.calls).toHaveLength(0);
    });
});
