import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { GuardChangesProvider } from "../GuardChanges";
import { ConsoleModeProvider } from "./mode";
import { AppTopbar } from "./AppTopbar";
import { ThemeProvider } from "../../ui/theme";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../../ui/config";

vi.mock("./homeData", () => ({
    useHomeData: () => ({ data: null, loading: false, error: null, updatedAt: null }),
    homeReadiness: () => ({
        activeAgents: 0,
        aiConnected: false,
        channelConnected: false,
        testDone: false,
        done: {},
        pending: [],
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
    useSession: () => ({ session: { orgs: [], scope: "global", kind: "token" } }),
}));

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
        <MemoryRouter>
            <ThemeProvider>
                <ConsoleModeProvider>
                    <GuardChangesProvider>
                        <UiConfigProvider initialConfig={config}>
                            <AppTopbar
                                orgs={[]}
                                orgId="org_1"
                                orgName="Old Market"
                                onOpenShortcuts={() => {}}
                            />
                        </UiConfigProvider>
                    </GuardChangesProvider>
                </ConsoleModeProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
    document.documentElement.removeAttribute("style");
    document.title = "";
});

describe("AppTopbar brand", () => {
    it("renders the configured product name and logo", () => {
        build({
            ...DEFAULT_UI_CONFIG,
            product_name: "Acme Ops",
            logo_url: "https://cdn.example.com/acme.svg",
        });

        const image = screen.getByRole("img", { name: "Acme Ops" });
        expect(image.tagName).toBe("IMG");
        expect(image).toHaveAttribute("src", "https://cdn.example.com/acme.svg");
    });

    it("renders the configured product name without the monogram in the top bar", () => {
        build({ ...DEFAULT_UI_CONFIG, product_name: "Acme Ops" });

        expect(screen.getByText("Acme Ops")).toBeInTheDocument();
        expect(document.querySelector(".poph-brand__monogram")).toBeNull();
    });

    it("keeps the default product name in the top bar without a monogram", () => {
        build(DEFAULT_UI_CONFIG);

        expect(screen.getByText("POP Harness")).toBeInTheDocument();
        expect(document.querySelector(".poph-brand__monogram")).toBeNull();
        expect(screen.queryByRole("img")).toBeNull();
    });
});
