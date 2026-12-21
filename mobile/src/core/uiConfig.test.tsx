jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import { Text } from "react-native";
import { render, waitFor } from "@testing-library/react-native";
import { configurePlatform, platform } from "@console/platform";
import { UiConfigProvider, platformUiConfigFetcher, useUiConfig, useUiConfigReady } from "./uiConfig";

const defaults = platform();

afterEach(() => {
    configurePlatform(defaults);
});

function Probe() {
    const config = useUiConfig();
    const ready = useUiConfigReady();
    return <Text>{`${config.product_name}|${ready ? "ready" : "loading"}`}</Text>;
}

describe("ui-config", () => {
    it("shows the product name from a stubbed ui-config", async () => {
        const fetcher = jest.fn(async () =>
            new Response(
                JSON.stringify({ product_name: "Stubbed Product", default_locale: "pt-BR" }),
                { status: 200, headers: { "Content-Type": "application/json" } },
            ),
        );
        const { getByText } = await render(
            <UiConfigProvider fetcher={fetcher as unknown as typeof fetch}>
                <Probe />
            </UiConfigProvider>,
        );
        await waitFor(() => expect(getByText("Stubbed Product|ready")).toBeTruthy());
        expect(fetcher).toHaveBeenCalledWith(
            "/admin/v1/ui-config",
            expect.objectContaining({ method: "GET" }),
        );
    });

    it("falls back to generic defaults when the fetch fails", async () => {
        const fetcher = jest.fn(async () => {
            throw new Error("offline");
        });
        const { getByText } = await render(
            <UiConfigProvider fetcher={fetcher as unknown as typeof fetch}>
                <Probe />
            </UiConfigProvider>,
        );
        await waitFor(() => expect(getByText("POP Harness|ready")).toBeTruthy());
    });

    it("prefixes the api base through the platform fetcher", async () => {
        const platformFetch = jest.fn(async () => new Response("ok", { status: 200 }));
        configurePlatform({ ...defaults, apiBase: "https://backend.example.com" });
        const original = platform().fetch;
        expect(original).not.toBe(platformFetch);
        configurePlatform({ fetch: platformFetch as unknown as typeof fetch });
        await platformUiConfigFetcher("/admin/v1/ui-config", { method: "GET" });
        expect(platformFetch).toHaveBeenCalledWith("https://backend.example.com/admin/v1/ui-config", {
            method: "GET",
        });
    });
});
