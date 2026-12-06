import { beforeEach, describe, expect, it, vi } from "vitest";
import { render, renderHook, screen, waitFor, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import type { HomeOperation as HomeOperationData } from "../../api/homeOperation";
import { HomeOperation, useHomeOperation } from "./HomeOperation";

const loader = vi.hoisted(() => ({ load: vi.fn() }));

vi.mock("../../api/homeOperation", () => ({
    loadHomeOperation: loader.load,
}));

function snapshot(overrides: Partial<HomeOperationData> = {}): HomeOperationData {
    const generated = 1_700_000_000_000;
    return {
        queue: {
            count: 3,
            oldest_waiting_at: generated - 18 * 60_000,
            department_id: "dep_1",
            department_name: "Reception",
        },
        ai: {
            count: 7,
            by_agent: [
                { agent_id: "ag_1", name: "Bia", count: 5 },
                { agent_id: "ag_2", name: "Léo", count: 2 },
            ],
        },
        team: { count: 2, mine: 1 },
        channels: {
            connected: 2,
            total: 2,
            online: true,
            items: [
                { channel: "whatsapp", connected: true, online: true },
                { channel: "site", connected: true, online: true },
            ],
        },
        generated_at: generated,
        ...overrides,
    };
}

function renderBlock() {
    return render(
        <MemoryRouter>
            <HomeOperation orgId="org_1" />
        </MemoryRouter>,
    );
}

describe("HomeOperation", () => {
    beforeEach(() => {
        loader.load.mockReset();
    });

    it("renders the four slots with the real numbers and routes", async () => {
        loader.load.mockResolvedValue(snapshot());
        const { container } = renderBlock();

        expect(await screen.findByText("Running now")).toBeVisible();
        expect(screen.getByText("12")).toBeVisible();
        expect(screen.getByText("Updated just now")).toBeVisible();

        const queue = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/inbox?scope=queue"]',
        );
        expect(queue).not.toBeNull();
        expect(queue?.className).toContain("poph-hm-metric--attention");
        expect(within(queue as HTMLElement).getByText("3")).toBeVisible();
        expect(within(queue as HTMLElement).getByText("18 MIN")).toBeVisible();
        expect(within(queue as HTMLElement).getByText("in Reception")).toBeVisible();
        expect(within(queue as HTMLElement).getByText("View queue")).toBeVisible();

        const ai = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/inbox?scope=ai"]',
        );
        expect(within(ai as HTMLElement).getByText("7")).toBeVisible();
        expect(within(ai as HTMLElement).getByText("being handled")).toBeVisible();
        expect(within(ai as HTMLElement).getByText("Bia (5) · Léo (2)")).toBeVisible();

        const team = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/inbox?scope=mine"]',
        );
        expect(within(team as HTMLElement).getByText("2")).toBeVisible();
        expect(within(team as HTMLElement).getByText("in progress")).toBeVisible();
        expect(within(team as HTMLElement).getByText("1 assigned to you")).toBeVisible();

        const channels = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/channels"]',
        );
        expect(within(channels as HTMLElement).getByText("2 of 2 connected")).toBeVisible();
        expect(within(channels as HTMLElement).getByText("WhatsApp · Site")).toBeVisible();
        expect(within(channels as HTMLElement).getByText("Online")).toBeVisible();
    });

    it("uses a provided snapshot without fetching it again", () => {
        loader.load.mockReturnValue(new Promise(() => undefined));
        render(
            <MemoryRouter>
                <HomeOperation
                    orgId="org_1"
                    operation={{ data: snapshot(), loading: false }}
                />
            </MemoryRouter>,
        );

        expect(screen.getByText("Running now")).toBeVisible();
        expect(loader.load).not.toHaveBeenCalled();
    });

    it("keeps at most three agent names in the AI footer", async () => {
        loader.load.mockResolvedValue(
            snapshot({
                ai: {
                    count: 10,
                    by_agent: [
                        { agent_id: "ag_1", name: "Bia", count: 4 },
                        { agent_id: "ag_2", name: "Léo", count: 3 },
                        { agent_id: "ag_3", name: "Dora", count: 2 },
                        { agent_id: "ag_4", name: "Eva", count: 1 },
                    ],
                },
            }),
        );
        const { container } = renderBlock();

        await screen.findByText("Running now");
        const ai = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/inbox?scope=ai"]',
        );
        expect(within(ai as HTMLElement).getByText("Bia (4) · Léo (3) · Dora (2)")).toBeVisible();
        expect(within(ai as HTMLElement).queryByText(/Eva/)).toBeNull();
    });

    it("maps the site aliases, element and uppercase kinds and keeps unknown kinds as the fallback", async () => {
        loader.load.mockResolvedValue(
            snapshot({
                channels: {
                    connected: 4,
                    total: 4,
                    online: true,
                    items: [
                        { channel: "webchat", connected: true, online: true },
                        { channel: "element", connected: true, online: true },
                        { channel: "WHATSAPP", connected: true, online: true },
                        { channel: "api", connected: true, online: true },
                    ],
                },
            }),
        );
        const { container } = renderBlock();

        await screen.findByText("Running now");
        const channels = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/channels"]',
        );
        expect(within(channels as HTMLElement).getByText("4 of 4 connected")).toBeVisible();
        expect(
            within(channels as HTMLElement).getByText("Site · Element · WhatsApp · Channel"),
        ).toBeVisible();
    });

    it("keeps the queue slot neutral and hides the age chip when the queue is empty", async () => {
        loader.load.mockResolvedValue(
            snapshot({
                queue: {
                    count: 0,
                    oldest_waiting_at: null,
                    department_id: null,
                    department_name: null,
                },
            }),
        );
        const { container } = renderBlock();

        await screen.findByText("Running now");
        const queue = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/inbox?scope=queue"]',
        );
        expect(queue?.className).not.toContain("poph-hm-metric--attention");
        expect(within(queue as HTMLElement).queryByText(/MIN/)).toBeNull();
        expect(within(queue as HTMLElement).getByText("0")).toBeVisible();
    });

    it("shows a skeleton in the same geometry while the snapshot loads", () => {
        loader.load.mockReturnValue(new Promise(() => undefined));
        const { container } = renderBlock();

        const card = container.querySelector(".poph-hm-operation__loading");
        expect(card?.getAttribute("aria-busy")).toBe("true");
        expect(container.querySelectorAll(".poph-hm-metric")).toHaveLength(4);
        expect(screen.queryByText("Running now")).toBeNull();
    });

    it("falls back to neutral values and logs the error when the snapshot fails", async () => {
        const error = new Error("offline");
        const logged = vi.spyOn(console, "error").mockImplementation(() => undefined);
        loader.load.mockRejectedValue(error);
        const { container } = renderBlock();

        expect(await screen.findByText("Running now")).toBeVisible();
        await waitFor(() => expect(logged).toHaveBeenCalledWith(expect.any(String), error));
        expect(screen.queryByText("Updated just now")).toBeNull();
        expect(screen.getByText("0 of 0 connected")).toBeVisible();

        const queue = container.querySelector<HTMLAnchorElement>(
            'a[href="/orgs/org_1/inbox?scope=queue"]',
        );
        expect(queue?.className).not.toContain("poph-hm-metric--attention");
        expect(within(queue as HTMLElement).queryByText(/MIN/)).toBeNull();
    });
});

describe("useHomeOperation", () => {
    beforeEach(() => {
        loader.load.mockReset();
    });

    it("returns the snapshot for the org", async () => {
        loader.load.mockResolvedValue(snapshot());
        const { result } = renderHook(() => useHomeOperation("org_1"));

        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.data?.ai.count).toBe(7);
        expect(loader.load).toHaveBeenCalledWith("org_1");
    });
});
