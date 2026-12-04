import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { AppSidebarRail } from "./AppSidebarRail";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../../ui/config";
import type { HomeCounts } from "./homeData";

vi.mock("./mode", () => ({
    useConsoleMode: () => ({
        mode: "essential",
        advanced: false,
        setMode: () => {},
        toggleMode: () => {},
    }),
}));

vi.mock("../health", () => ({
    useHealth: () => ({
        health: { status: "ok", version: "1.0.0" },
        disconnected: false,
        degraded: false,
    }),
}));

vi.mock("../../session/Session", () => ({
    useSession: () => ({ canAdmin: false }),
}));

const COUNTS: HomeCounts = { agents: 0, knowledge: 0, channels: 0 };

function build(config: UiConfig) {
    vi.stubGlobal(
        "fetch",
        vi.fn(
            async () =>
                new Response(JSON.stringify(config), {
                    status: 200,
                    headers: { "Content-Type": "application/json" },
                }),
        ),
    );
    return render(
        <MemoryRouter initialEntries={["/orgs/org_1/inicio"]}>
            <UiConfigProvider initialConfig={config}>
                <AppSidebarRail orgId="org_1" counts={COUNTS} onOpenShortcuts={() => {}} />
            </UiConfigProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
    document.documentElement.removeAttribute("style");
    document.title = "";
});

describe("AppSidebarRail external links", () => {
    it("renders each configured link as an external anchor", () => {
        build({
            ...DEFAULT_UI_CONFIG,
            links: [
                { label: "Documentation", url: "https://docs.example.com" },
                { label: "Status", url: "https://status.example.com" },
            ],
        });

        const documentation = screen.getByRole("link", { name: "Documentation" });
        expect(documentation).toHaveAttribute("href", "https://docs.example.com");
        expect(documentation).toHaveAttribute("target", "_blank");
        expect(documentation).toHaveAttribute("rel", "noopener noreferrer");

        const status = screen.getByRole("link", { name: "Status" });
        expect(status).toHaveAttribute("href", "https://status.example.com");
        expect(status).toHaveAttribute("target", "_blank");
        expect(status).toHaveAttribute("rel", "noopener noreferrer");
    });

    it("keeps the rail unchanged when there are no links", () => {
        build(DEFAULT_UI_CONFIG);

        expect(document.querySelectorAll(".poph-navrail__link")).toHaveLength(0);
        expect(screen.getByRole("link", { name: "Home" })).toHaveAttribute(
            "href",
            "/orgs/org_1/inicio",
        );
    });
});
