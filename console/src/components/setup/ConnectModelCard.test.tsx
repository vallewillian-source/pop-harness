import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { InstanceModel } from "../../api/instanceModel";
import { ConnectModelCard } from "./ConnectModelCard";

type Call = {
    method: string;
    url: string;
    body: Record<string, unknown> | null;
};

type Handler = (call: Call) => Promise<Response> | Response;

function json(status: number, body: unknown): Response {
    return new Response(JSON.stringify(body), {
        status,
        headers: { "content-type": "application/json" },
    });
}

function installFetch(handler: Handler): Call[] {
    const calls: Call[] = [];
    vi.stubGlobal(
        "fetch",
        vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
            const url =
                typeof input === "string"
                    ? input
                    : input instanceof URL
                      ? input.toString()
                      : input.url;
            const method = (init?.method ?? "GET").toUpperCase();
            let body: Record<string, unknown> | null = null;
            if (typeof init?.body === "string") {
                try {
                    body = JSON.parse(init.body) as Record<string, unknown>;
                } catch {
                    body = null;
                }
            }
            const call = { method, url, body };
            calls.push(call);
            return handler(call);
        }),
    );
    return calls;
}

function modelJson(overrides: {
    effective?: Partial<InstanceModel["effective"]>;
    saved?: Partial<InstanceModel["saved"]>;
    reload?: Partial<InstanceModel["reload"]>;
} = {}): InstanceModel {
    return {
        effective: {
            url_base: "",
            model: "",
            has_key: false,
            url_base_source: "default",
            model_source: "default",
            key_source: "default",
            url_base_read_only: false,
            model_read_only: false,
            key_read_only: false,
            ...overrides.effective,
        },
        saved: {
            url_base: "",
            model: "",
            has_key: false,
            ...overrides.saved,
        },
        reload: {
            state: "idle",
            generation: 0,
            reason: null,
            ...overrides.reload,
        },
    };
}

const CONFIGURED = modelJson({
    effective: {
        url_base: "https://openrouter.ai/api/v1",
        model: "deepseek/deepseek-v4.1-flash",
        has_key: true,
        url_base_source: "saved",
        model_source: "saved",
        key_source: "saved",
    },
    saved: {
        url_base: "https://openrouter.ai/api/v1",
        model: "deepseek/deepseek-v4.1-flash",
        has_key: true,
    },
    reload: { state: "applied", generation: 7, reason: null },
});

function renderCard(
    model: InstanceModel,
    onApplied = vi.fn(),
    timing: { pollIntervalMs?: number; pollTimeoutMs?: number } = {},
) {
    render(
        <ConnectModelCard
            model={model}
            onApplied={onApplied}
            pollIntervalMs={timing.pollIntervalMs}
            pollTimeoutMs={timing.pollTimeoutMs}
        />,
    );
    return onApplied;
}

function fields() {
    return {
        address: document.getElementById("poph-setup-address") as HTMLInputElement,
        model: document.getElementById("poph-setup-model") as HTMLInputElement,
        key: document.getElementById("poph-setup-key") as HTMLInputElement,
    };
}

async function fillValid(user: ReturnType<typeof userEvent.setup>, key = "sk-test-secret") {
    const input = fields();
    await user.type(input.address, "https://openrouter.ai/api/v1");
    await user.type(input.model, "deepseek/deepseek-v4.1-flash");
    if (key !== "") await user.type(input.key, key);
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("ConnectModelCard", () => {
    it("shows the empty state and the PRD copy", () => {
        renderCard(modelJson());
        expect(screen.getByRole("heading", { name: "Connect a model" })).toBeInTheDocument();
        expect(
            screen.getByText(
                "The assistant needs a language model to answer. Use a provider or a model on your own server.",
            ),
        ).toBeInTheDocument();
        const input = fields();
        expect(input.address).toHaveValue("");
        expect(input.model).toHaveValue("");
        expect(input.key).toHaveValue("");
        expect(input.key).toHaveAttribute("type", "password");
        expect(screen.getByRole("button", { name: "Test" })).toBeEnabled();
        expect(screen.getByRole("button", { name: "Save" })).toBeEnabled();
    });

    it("shows read-only fields with their origin and never sends the saved key back", () => {
        renderCard(
            modelJson({
                effective: {
                    url_base: "https://file.example/v1",
                    model: "file-model",
                    has_key: true,
                    url_base_source: "file",
                    model_source: "environment",
                    key_source: "environment",
                    url_base_read_only: true,
                    model_read_only: true,
                    key_read_only: true,
                },
                saved: { url_base: "https://saved.example/v1", model: "saved-model", has_key: true },
            }),
        );
        const input = fields();
        expect(input.address).toBeDisabled();
        expect(input.address).toHaveValue("https://file.example/v1");
        expect(screen.getByText("Read-only: comes from poph.toml.")).toBeInTheDocument();
        expect(input.model).toBeDisabled();
        expect(input.model).toHaveValue("file-model");
        expect(
            screen.getByText("Read-only: comes from an environment variable."),
        ).toBeInTheDocument();
        expect(input.key).toBeDisabled();
        expect(input.key).toHaveValue("");
        expect(screen.getByText("Read-only: the key comes from an environment variable.")).toBeInTheDocument();
    });

    it("shows the saved-key placeholder and lets the operator reveal a typed key", async () => {
        const user = userEvent.setup();
        renderCard(
            modelJson({
                effective: {
                    url_base: "https://openrouter.ai/api/v1",
                    model: "m",
                    has_key: true,
                    url_base_source: "saved",
                    model_source: "saved",
                    key_source: "saved",
                },
                saved: { url_base: "https://openrouter.ai/api/v1", model: "m", has_key: true },
            }),
        );
        const input = fields();
        expect(input.key).toHaveAttribute("placeholder", "Saved key (leave blank to keep it)");
        await user.type(input.key, "new-secret");
        expect(input.key).toHaveAttribute("type", "password");
        await user.click(screen.getByRole("button", { name: "Show API key" }));
        expect(input.key).toHaveAttribute("type", "text");
        await user.click(screen.getByRole("button", { name: "Hide API key" }));
        expect(input.key).toHaveAttribute("type", "password");
    });

    it("shows the testing state while the request runs and sends the candidate", async () => {
        const user = userEvent.setup();
        let release: (() => void) | null = null;
        const calls = installFetch(
            () =>
                new Promise<Response>((resolve) => {
                    release = () => resolve(json(200, {
                        state: "ok_with_tool",
                        message: "raw provider message",
                        tool_called: true,
                        http_status: 200,
                        detail: "RAW-PROVIDER-DETAIL",
                    }));
                }),
        );
        renderCard(modelJson());
        await fillValid(user);
        await user.click(screen.getByRole("button", { name: "Test" }));
        expect(await screen.findByText("Testing the connection…")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Test" })).toHaveAttribute("aria-busy", "true");
        await waitFor(() => expect(release).not.toBeNull());
        release!();
        expect(await screen.findByText("The model answered and can use tools.")).toBeInTheDocument();
        expect(calls).toHaveLength(1);
        expect(calls[0]!.url).toContain("/admin/v1/instance/model/test");
        expect(calls[0]!.body).toEqual({
            url_base: "https://openrouter.ai/api/v1",
            model: "deepseek/deepseek-v4.1-flash",
            api_key: "sk-test-secret",
        });
    });

    it("maps every test state to its own catalog text and never shows the provider message or detail", async () => {
        const user = userEvent.setup();
        const cases: [string, string][] = [
            ["ok_with_tool", "The model answered and can use tools."],
            [
                "ok_without_tool",
                "The model answered but did not call the tool. Lookups in the knowledge base may fail. Try another model.",
            ],
            [
                "no_connection",
                "No answer from this address. From a container, 127.0.0.1 is the container itself.",
            ],
            ["key_refused", "The provider refused the API key. Check the key and try again."],
            ["model_not_found", "The provider did not find this model. Check the model name and try again."],
            [
                "invalid_configuration",
                "The model settings are not valid. Check the address, the model and the key.",
            ],
            ["provider_error", "The provider answered with an unexpected status. Check the provider and try again."],
            ["invalid_response", "The provider answered with something this test could not read."],
            ["something_new", "The test did not return a known result. Try again."],
        ];
        let state = "";
        installFetch(() =>
            json(200, {
                state,
                message: "RAW-PROVIDER-MESSAGE",
                tool_called: state === "ok_with_tool",
                http_status: 401,
                detail: "RAW-PROVIDER-DETAIL",
            }),
        );
        renderCard(modelJson());
        await fillValid(user);
        for (const [code, expected] of cases) {
            state = code;
            await user.click(screen.getByRole("button", { name: "Test" }));
            expect(await screen.findByText(expected)).toBeInTheDocument();
            expect(screen.queryByText(/RAW-PROVIDER/)).toBeNull();
        }
    });

    it("validates the required fields before calling the API and links the error to the field", async () => {
        const user = userEvent.setup();
        const calls = installFetch(() => json(200, {}));
        renderCard(modelJson());
        await user.click(screen.getByRole("button", { name: "Save" }));
        expect(await screen.findByText("Enter the provider address.")).toBeInTheDocument();
        expect(screen.getByText("Enter the model name.")).toBeInTheDocument();
        expect(fields().address).toHaveAttribute("aria-invalid", "true");
        expect(calls).toHaveLength(0);
    });

    it("saves, shows the applying state, tolerates a restart gap and ends applied", async () => {
        const user = userEvent.setup();
        let polls = 0;
        const calls = installFetch((call) => {
            if (call.method === "PUT") {
                return json(200, modelJson({ reload: { state: "applying", generation: 7 } }));
            }
            polls += 1;
            if (polls === 1) return Promise.reject(new TypeError("connection refused"));
            if (polls === 2) {
                return json(200, modelJson({ reload: { state: "applying", generation: 7 } }));
            }
            return json(200, CONFIGURED);
        });
        const onApplied = renderCard(modelJson(), vi.fn(), {
            pollIntervalMs: 5,
            pollTimeoutMs: 500,
        });
        await fillValid(user);
        await user.click(screen.getByRole("button", { name: "Save" }));
        expect(
            await screen.findByText("Applying the change. The server restarts in a few seconds."),
        ).toBeInTheDocument();
        await waitFor(() => expect(onApplied).toHaveBeenCalledTimes(1));
        expect(onApplied.mock.calls[0]![0]).toMatchObject({ effective: { has_key: true } });
        expect(await screen.findByText("The model is connected.")).toBeInTheDocument();
        expect(calls.filter((call) => call.method === "GET").length).toBeGreaterThanOrEqual(3);
        const put = calls.find((call) => call.method === "PUT")!;
        expect(put.body).toEqual({
            url_base: "https://openrouter.ai/api/v1",
            model: "deepseek/deepseek-v4.1-flash",
            api_key: "sk-test-secret",
        });
    });

    it("omits api_key on PUT when the field stays blank", async () => {
        const user = userEvent.setup();
        const calls = installFetch((call) => {
            if (call.method === "PUT") {
                return json(200, modelJson({ reload: { state: "applied", generation: 3 } }));
            }
            return json(200, CONFIGURED);
        });
        renderCard(
            modelJson({
                effective: {
                    url_base: "https://openrouter.ai/api/v1",
                    model: "saved-model",
                    has_key: false,
                    url_base_source: "saved",
                    model_source: "saved",
                },
                saved: { url_base: "https://openrouter.ai/api/v1", model: "saved-model", has_key: false },
            }),
            vi.fn(),
            { pollIntervalMs: 5, pollTimeoutMs: 50 },
        );
        await user.click(screen.getByRole("button", { name: "Save" }));
        await waitFor(() => expect(calls.some((call) => call.method === "PUT")).toBe(true));
        const put = calls.find((call) => call.method === "PUT")!;
        expect(put.body).toEqual({
            url_base: "https://openrouter.ai/api/v1",
            model: "saved-model",
        });
        expect(put.body).not.toHaveProperty("api_key");
    });

    it("shows the sanitized reason when the server reverts the change", async () => {
        const user = userEvent.setup();
        const onApplied = vi.fn();
        installFetch((call) => {
            if (call.method === "PUT") {
                return json(200, modelJson({ reload: { state: "applying", generation: 4 } }));
            }
            return json(
                200,
                modelJson({
                    reload: { state: "reverted", generation: 4, reason: "provider key rejected" },
                }),
            );
        });
        renderCard(modelJson(), onApplied, { pollIntervalMs: 5, pollTimeoutMs: 200 });
        await fillValid(user);
        await user.click(screen.getByRole("button", { name: "Save" }));
        expect(await screen.findByText("The server reverted the change")).toBeInTheDocument();
        expect(screen.getByText("Reason: provider key rejected")).toBeInTheDocument();
        expect(onApplied).not.toHaveBeenCalled();
        expect(screen.getByRole("button", { name: "Save" })).toBeEnabled();
    });

    it("shows the server-did-not-come-back state after the poll deadline and recovers on Check again", async () => {
        const user = userEvent.setup();
        let down = true;
        const onApplied = vi.fn();
        installFetch((call) => {
            if (call.method === "PUT") {
                return json(200, modelJson({ reload: { state: "applying", generation: 7 } }));
            }
            if (down) return Promise.reject(new TypeError("connection refused"));
            return json(200, CONFIGURED);
        });
        renderCard(modelJson(), onApplied, { pollIntervalMs: 5, pollTimeoutMs: 20 });
        await fillValid(user);
        await user.click(screen.getByRole("button", { name: "Save" }));
        expect(await screen.findByText("The server did not come back")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
        down = false;
        await user.click(screen.getByRole("button", { name: "Check again" }));
        await waitFor(() => expect(onApplied).toHaveBeenCalledTimes(1));
        expect(await screen.findByText("The model is connected.")).toBeInTheDocument();
    });

    it("maps read_only_field to the field and source", async () => {
        const user = userEvent.setup();
        installFetch(() =>
            json(409, {
                code: "read_only_field",
                message: "field model is read-only",
                details: { field: "model", source: "file" },
            }),
        );
        renderCard(modelJson());
        await fillValid(user);
        await user.click(screen.getByRole("button", { name: "Save" }));
        expect(
            await screen.findByText("Model is read-only: it comes from poph.toml. Change it there instead."),
        ).toBeInTheDocument();
        expect(fields().model).toBeDisabled();
    });

    it("maps validation_error to the returned field", async () => {
        const user = userEvent.setup();
        installFetch(() =>
            json(400, {
                code: "validation_error",
                message: "invalid url_base",
                details: { field: "url_base", reason: "not a URL" },
            }),
        );
        renderCard(modelJson());
        await fillValid(user);
        await user.click(screen.getByRole("button", { name: "Save" }));
        expect(
            await screen.findByText("The provider address must be an http:// or https:// URL with a host."),
        ).toBeInTheDocument();
        expect(fields().address).toHaveAttribute("aria-invalid", "true");
        await waitFor(() => expect(fields().address).toHaveFocus());
    });

    it("explains reload_in_progress, managed_mode_required and forbidden PUT errors", async () => {
        const user = userEvent.setup();
        let response: { status: number; body: unknown } = {
            status: 409,
            body: { code: "reload_in_progress", message: "busy", details: null },
        };
        installFetch(() => json(response.status, response.body));
        renderCard(modelJson());
        await fillValid(user);
        const save = () => user.click(screen.getByRole("button", { name: "Save" }));

        await save();
        expect(
            await screen.findByText("Another change is already being applied. Wait for it to finish and try again."),
        ).toBeInTheDocument();

        response = {
            status: 409,
            body: { code: "managed_mode_required", message: "not managed", details: null },
        };
        await save();
        expect(
            await screen.findByText(/The browser setup is available only in managed mode/),
        ).toBeInTheDocument();

        response = { status: 403, body: { code: "forbidden", message: "no", details: null } };
        await save();
        expect(
            await screen.findByText("This access cannot change the instance model. Sign in with the global token."),
        ).toBeInTheDocument();
    });

    it("maps a failed test request to a catalog message", async () => {
        const user = userEvent.setup();
        installFetch(() =>
            json(409, { code: "managed_mode_required", message: "not managed", details: null }),
        );
        renderCard(modelJson());
        await fillValid(user);
        await user.click(screen.getByRole("button", { name: "Test" }));
        expect(
            await screen.findByText(/The browser setup is available only in managed mode/),
        ).toBeInTheDocument();
    });
});
