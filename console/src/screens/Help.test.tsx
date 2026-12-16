import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { ConsoleModeProvider } from "../components/shell/mode";
import { Help } from "./Help";
import { UiConfigProvider } from "../ui/UiConfigProvider";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../ui/config";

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
        <MemoryRouter initialEntries={["/orgs/org_1/ajuda"]}>
            <ConsoleModeProvider>
                <UiConfigProvider initialConfig={config}>
                    <Routes>
                        <Route path="/orgs/:orgId/ajuda" element={<Help />} />
                    </Routes>
                </UiConfigProvider>
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

beforeEach(() => {
    window.localStorage.setItem("poph-console.mode", "advanced");
});

afterEach(() => {
    window.localStorage.clear();
    vi.unstubAllGlobals();
    document.documentElement.removeAttribute("style");
    document.title = "";
});

describe("Help support card", () => {
    it("points to the configured help URL as an external link", () => {
        build({
            ...DEFAULT_UI_CONFIG,
            help: { text: "Talk to support", url: "https://support.example.com" },
        });

        const link = screen.getByRole("link", { name: "Talk to support" });
        expect(link).toHaveAttribute("href", "https://support.example.com");
        expect(link).toHaveAttribute("target", "_blank");
        expect(link).toHaveAttribute("rel", "noopener noreferrer");
        expect(screen.queryByRole("button", { name: "Open Diagnostics" })).toBeNull();
    });

    it("falls back to the support action label when the help text is empty", () => {
        build({
            ...DEFAULT_UI_CONFIG,
            help: { text: "", url: "https://support.example.com" },
        });

        const link = screen.getByRole("link", { name: "Open Diagnostics" });
        expect(link).toHaveAttribute("href", "https://support.example.com");
    });

    it("keeps the Diagnostics action when there is no help URL", () => {
        build(DEFAULT_UI_CONFIG);

        expect(screen.getByRole("button", { name: "Open Diagnostics" })).toBeInTheDocument();
        expect(screen.queryByRole("link", { name: "Open Diagnostics" })).toBeNull();
    });
});

describe("Help sections", () => {
    it("shows topics, first steps, company links and the Department glossary term", () => {
        build(DEFAULT_UI_CONFIG);

        expect(screen.getByRole("heading", { name: "Where to start" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: "First steps" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: "Manage the company" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 3, name: "Department" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "AI Models" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Access Keys" })).toBeInTheDocument();
    });
});

describe("Help header", () => {
    it("has the side menu name as its only h1 and no eyebrow or description", () => {
        const view = build(DEFAULT_UI_CONFIG);

        expect(screen.getAllByRole("heading", { level: 1 })).toHaveLength(1);
        expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(/^Help$/);
        const header = view.container.querySelector("header.poph-page-header") as HTMLElement;
        expect(header).not.toBeNull();
        expect(header.querySelector("p")).toBeNull();
    });
});
