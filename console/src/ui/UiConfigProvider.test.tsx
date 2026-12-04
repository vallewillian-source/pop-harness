import { act, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { DEFAULT_UI_CONFIG, type UiConfig } from "./config";
import { UiConfigProvider, useUiConfig } from "./UiConfigProvider";

const CUSTOM: UiConfig = {
    product_name: "Acme Ops",
    logo_url: "",
    login_url: "",
    return_param: "",
    token_param: "",
    help: { text: "", url: "" },
    theme: { accent: "#ff8800", surface: "#101010" },
    links: [],
};

const LOADED: UiConfig = {
    ...CUSTOM,
    product_name: "Loaded Ops",
    theme: { accent: "#00aa88" },
};

function Probe() {
    const config = useUiConfig();
    return <span data-testid="product">{config.product_name}</span>;
}

function serve(config: UiConfig) {
    const fetcher = vi.fn(
        async (_input: RequestInfo | URL, _init?: RequestInit) => ({
            ok: true,
            json: async () => config,
        }),
    );
    vi.stubGlobal("fetch", fetcher);
    return fetcher;
}

afterEach(() => {
    vi.unstubAllGlobals();
    document.documentElement.removeAttribute("style");
    document.documentElement.removeAttribute("data-theme");
    document.title = "";
});

describe("UiConfigProvider", () => {
    it("renders the initial config immediately and applies it", async () => {
        let resolveFetch: ((value: Response) => void) | undefined;
        const fetcher = vi.fn(
            (_input: RequestInfo | URL, _init?: RequestInit) =>
                new Promise<Response>((resolve) => {
                    resolveFetch = resolve;
                }),
        );
        vi.stubGlobal("fetch", fetcher);

        render(
            <UiConfigProvider initialConfig={CUSTOM}>
                <Probe />
            </UiConfigProvider>,
        );

        expect(screen.getByTestId("product")).toHaveTextContent("Acme Ops");
        expect(document.title).toBe("Acme Ops — Console");
        expect(document.documentElement.style.getPropertyValue("--pop-accent")).toBe(
            "#ff8800",
        );
        expect(document.documentElement.style.getPropertyValue("--poph-accent")).toBe(
            "#ff8800",
        );

        await act(async () => {
            resolveFetch?.(
                new Response(JSON.stringify(LOADED), { status: 200 }),
            );
            await Promise.resolve();
        });

        await waitFor(() =>
            expect(screen.getByTestId("product")).toHaveTextContent("Loaded Ops"),
        );
        expect(document.title).toBe("Loaded Ops — Console");
        expect(document.documentElement.style.getPropertyValue("--pop-accent")).toBe(
            "#00aa88",
        );
        expect(document.documentElement.style.getPropertyValue("--poph-accent")).toBe(
            "#00aa88",
        );
    });

    it("sets the title and both CSS variable families without touching data-theme", async () => {
        document.documentElement.setAttribute("data-theme", "light");
        serve(CUSTOM);

        render(
            <UiConfigProvider>
                <Probe />
            </UiConfigProvider>,
        );

        await waitFor(() =>
            expect(screen.getByTestId("product")).toHaveTextContent("Acme Ops"),
        );

        expect(document.title).toBe("Acme Ops — Console");
        expect(document.documentElement.style.getPropertyValue("--pop-accent")).toBe(
            "#ff8800",
        );
        expect(document.documentElement.style.getPropertyValue("--poph-accent")).toBe(
            "#ff8800",
        );
        expect(document.documentElement.style.getPropertyValue("--pop-surface")).toBe(
            "#101010",
        );
        expect(document.documentElement.style.getPropertyValue("--poph-surface")).toBe(
            "#101010",
        );
        expect(document.documentElement.getAttribute("data-theme")).toBe("light");
    });

    it("leaves the title and the CSS variables as they are when the load returns the defaults", async () => {
        document.title = "POP Harness — Console";
        document.documentElement.style.setProperty("--pop-accent", "rgb(1, 2, 3)");
        const fetcher = vi.fn(async () => new Response("", { status: 404 }));
        vi.stubGlobal("fetch", fetcher);

        render(
            <UiConfigProvider>
                <Probe />
            </UiConfigProvider>,
        );

        await waitFor(() =>
            expect(screen.getByTestId("product")).toHaveTextContent(
                DEFAULT_UI_CONFIG.product_name,
            ),
        );

        expect(document.title).toBe("POP Harness — Console");
        expect(document.documentElement.style.getPropertyValue("--pop-accent")).toBe(
            "rgb(1, 2, 3)",
        );
        expect(document.documentElement.style.getPropertyValue("--poph-accent")).toBe("");
    });
});
