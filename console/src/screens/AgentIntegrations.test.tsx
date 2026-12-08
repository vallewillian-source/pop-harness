
import { afterEach, describe, expect, it } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { I18nProvider, setLocale } from "../i18n";

afterEach(() => {
    setLocale("en-US");
});
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { AgentIntegrations } from "./AgentIntegrations";

const ORG = "org_1";
const AGENT = "ag_1";
const LIST = `/agents/${AGENT}/integrations`;

const AGENT_JSON = {
    id: AGENT,
    org_id: ORG,
    name: "Beatriz",
    slug: "beatriz",
    description: "",
    status: "active",
    default_department_id: "dep_1",
    human_handoff_enabled: false,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

type Integration = {
    id: string;
    kind: string;
    status: string;
    connection_state: string;
    version: number;
    has_secret: boolean;
    configuration?: Record<string, unknown> | null;
    secrets_filled?: string[] | null;
};

function integration(partial: Partial<Integration> & { id: string }): Integration {
    return {
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version: 1,
        has_secret: false,
        configuration: null,
        secrets_filled: [],
        ...partial,
    };
}

const MANIFEST_ECHO = {
    name: "Echo (example)",
    kind: "eco",
    version: "0.1.0",
    protocol: 1,
    configuration: {
        type: "object",
        properties: {
            mode: {
                type: "string",
                enum: ["inverter"],
                default: "inverter",
                description: "The echo only has the mode that reverses the text.",
            },
            sender: {
                type: "string",
                minLength: 1,
                title: "Sender name",
                description: "Name the echo signs on the answers.",
            },
        },
        required: ["sender"],
    },
    secrets: {
        type: "object",
        properties: {
            token: {
                type: "string",
                title: "Channel token",
                description: "Credential the echo would receive from the channel in the handshake.",
            },
        },
        required: ["token"],
    },
};

const MANIFEST_SMS = {
    name: "SMS (example)",
    kind: "sms",
    version: "1.0.0",
    protocol: 1,
    configuration: {
        type: "object",
        properties: {
            sender: { type: "string", title: "Sender" },
            attempts: { type: "integer", minimum: 1, maximum: 5, default: 3 },
        },
        required: ["sender"],
    },
    secrets: {
        type: "object",
        properties: { key: { type: "string", title: "Key" } },
    },
};

const MANIFESTS: Record<string, unknown> = { eco: MANIFEST_ECHO, sms: MANIFEST_SMS };

function build() {
    return render(
        <I18nProvider>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/integrations`]}>
                <GuardChangesProvider>
                    <Routes>
                        <Route
                            path="/orgs/:orgId/agents/:agentId/integrations"
                            element={<AgentIntegrations />}
                        />
                        <Route path="/orgs/:orgId/agents" element={<div>Agents screen</div>} />
                    </Routes>
                </GuardChangesProvider>
            </MemoryRouter>
        </I18nProvider>,
    );
}

async function chooseInMenu(
    user: ReturnType<typeof userEvent.setup>,
    trigger: string,
    action: string,
) {
    await user.click(await screen.findByRole("button", { name: trigger }));
    await user.click(await screen.findByRole("menuitem", { name: action }));
}

function serverWith(
    initial: Integration[],
    options: {
        onCreate?: () => { status: number; body?: unknown };
        onChange?: () => { status: number; body?: unknown };
        onQrcode?: () => { status: number; body?: unknown };
        onState?: () => { status: number; body?: unknown };
        onDisconnect?: (call: { headers: Record<string, string> }) => {
            status: number;
            body?: unknown;
        };
        onManifest?: (kind: string) => { status: number; body?: unknown } | undefined;
        connected?: boolean;
    } = {},
) {
    const state = { items: [...initial], opened: options.connected ?? false, pairings: 0 };
    const pathId = (url: string) => url.split(`${LIST}/`)[1]?.split("/")[0] ?? "";
    const server = new FakeServer()
        .respond("GET", "/manifests/", (call) => {
            const kind = call.url.split("/manifests/")[1] ?? "";
            const own = options.onManifest?.(kind);
            if (own) return own;
            const manifest = MANIFESTS[kind];
            return manifest
                ? { status: 200, body: manifest }
                : apiError(404, "not_found", `manifest \`${kind}\` not found`);
        })
        .respond("POST", "/whatsapp/qrcode", (call) => {
            if (options.onQrcode) return options.onQrcode();
            const id = pathId(call.url);
            const current = state.items.find((item) => item.id === id);
            if (!current) return apiError(404, "not_found", "integration not found");
            if (state.opened) {
                state.items = state.items.map((item) =>
                    item.id === id ? { ...item, connection_state: "connected" } : item,
                );
                return {
                    status: 200,
                    body: {
                        integration_id: id,
                        instance: "loja",
                        state: "open",
                        connection_state: "connected",
                        qrcode: null,
                        pairing_code: null,
                    },
                };
            }
            state.pairings += 1;
            state.items = state.items.map((item) =>
                item.id === id ? { ...item, connection_state: "awaiting_scan" } : item,
            );
            return {
                status: 200,
                body: {
                    integration_id: id,
                    instance: "loja",
                    state: "connecting",
                    connection_state: "awaiting_scan",
                    qrcode: {
                        base64: `data:image/png;base64,QR-FALSO-${state.pairings}`,
                        code: "2@codigo-falso",
                        count: state.pairings,
                    },
                    expires_at: null,
                    pairing_code: "ABCD-1234",
                },
            };
        })
        .respond("GET", "/whatsapp/state", (call) => {
            if (options.onState) return options.onState();
            const id = pathId(call.url);
            const connection_state = state.opened ? "connected" : "disconnected";
            state.items = state.items.map((item) =>
                item.id === id ? { ...item, connection_state } : item,
            );
            return {
                status: 200,
                body: {
                    integration_id: id,
                    instance: "loja",
                    state: state.opened ? "open" : "close",
                    connection_state,
                },
            };
        })
        .respond("POST", "/whatsapp/disconnect", (call) => {
            if (options.onDisconnect) return options.onDisconnect(call);
            const id = pathId(call.url);
            state.opened = false;
            state.items = state.items.map((item) =>
                item.id === id ? { ...item, connection_state: "disconnected" } : item,
            );
            return {
                status: 200,
                body: {
                    integration_id: id,
                    instance: "loja",
                    connection_state: "disconnected",
                    disconnected: true,
                },
            };
        })
        .respond("PATCH", `${LIST}/`, (call) => {
            if (options.onChange) return options.onChange();
            const id = call.url.split(`${LIST}/`)[1] ?? "";
            const body = call.body as {
                status?: string;
                config_json?: Record<string, unknown>;
                secrets?: Record<string, string>;
            };
            const current = state.items.find((item) => item.id === id);
            if (!current) return apiError(404, "not_found", "integration not found");
            const filled = body.secrets
                ? [
                      ...new Set([
                          ...(current.secrets_filled ?? []),
                          ...Object.keys(body.secrets),
                      ]),
                  ].filter((name) => (body.secrets![name] ?? "x") !== "")
                : (current.secrets_filled ?? []);
            const changed = {
                ...current,
                status: body.status ?? current.status,
                configuration: body.config_json ?? current.configuration ?? null,
                secrets_filled: filled,
                has_secret: filled.length > 0 || current.has_secret,
                version: current.version + 1,
            };
            state.items = state.items.map((item) => (item.id === id ? changed : item));
            return { status: 200, body: changed };
        })
        .respond("GET", `${LIST}/`, (call) => {
            const id = call.url.split(`${LIST}/`)[1] ?? "";
            const found = state.items.find((item) => item.id === id);
            return found
                ? { status: 200, body: found }
                : apiError(404, "not_found", "integration not found");
        })
        .respond("DELETE", `${LIST}/`, (call) => {
            const id = call.url.split(`${LIST}/`)[1] ?? "";
            state.items = state.items.filter((item) => item.id !== id);
            return { status: 200, body: { deleted: true } };
        })
        .respond("POST", LIST, (call) => {
            if (options.onCreate) return options.onCreate();
            const body = call.body as {
                kind: string;
                status?: string;
                config_json?: Record<string, unknown>;
                secrets?: Record<string, string>;
            };
            const created = integration({
                id: "int_nova",
                kind: body.kind,
                status: body.status ?? "active",
                connection_state: "disconnected",
                configuration: body.config_json ?? null,
                secrets_filled: body.secrets ? Object.keys(body.secrets) : [],
                has_secret: !!body.secrets,
            });
            state.items = [...state.items, created];
            return { status: 201, body: created };
        })
        .respond("GET", LIST, () => ({
            status: 200,
            body: { items: state.items, next_cursor: null },
        }))
        .respond("GET", `/agents/${AGENT}`, { status: 200, body: AGENT_JSON })
        .respond("GET", `/admin/v1/orgs/${ORG}`, {
            status: 200,
            body: { id: ORG, name: "Test Clinic", status: "active", version: 1 },
        });
    return { server: server.install(), state };
}

describe("Integrations tab", () => {
    it("lists kind, status, connection and flags the secret without showing the value", async () => {
        serverWith([
            integration({ id: "int_1", has_secret: true, connection_state: "connected" }),
            integration({
                id: "int_2",
                kind: "eco",
                status: "inactive",
                connection_state: "awaiting_scan",
            }),
        ]);
        build();

        expect(await screen.findByText("whatsapp")).toBeInTheDocument();
        expect(screen.getByText("eco")).toBeInTheDocument();
        expect(screen.getAllByText("Active").length).toBeGreaterThan(0);
        expect(screen.getAllByText("Inactive").length).toBeGreaterThan(0);
        expect(screen.getByText("saved (not shown)")).toBeInTheDocument();
        expect(screen.getByText("no secret")).toBeInTheDocument();
        expect(screen.getAllByText("Connected").length).toBeGreaterThan(0);
        expect(screen.getAllByText("Awaiting QR scan").length).toBeGreaterThan(0);
        expect(screen.getByText("Configuration via plugin form")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Disconnect device" })).toBeInTheDocument();
        expect(screen.getByText("WhatsApp: pairing and connection")).toBeInTheDocument();

        const table = screen.getByRole("table", { name: "Assistant integrations" });
        expect(within(table).getByRole("columnheader", { name: "Connection" })).toBeInTheDocument();
        expect(
            within(table).getByRole("button", { name: "Actions for whatsapp (int_1)" }),
        ).toBeInTheDocument();
        expect(document.querySelector(".sofa-card")).not.toBeInTheDocument();
    });

    it("creates sending only kind and status and shows the integration in the list", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        expect(await screen.findByText("No integrations on this assistant")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "whatsapp");
        await user.selectOptions(within(modal).getByLabelText(/Status/), "inactive");
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        const send = server.callsFor("POST", LIST)[0]!;
        expect(send.body).toEqual({ kind: "whatsapp", status: "inactive" });
        expect(await screen.findByText("Integration whatsapp created.")).toBeInTheDocument();
        expect(await screen.findByText("whatsapp")).toBeInTheDocument();
    });

    it("does not call the API when the kind is empty", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        expect(
            await within(modal).findByText("enter the integration type (for example, whatsapp)"),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", LIST)).toHaveLength(0);
    });

    it("shows the real API reason when the creation is refused", async () => {
        const user = userEvent.setup();
        serverWith([], {
            onCreate: () =>
                apiError(422, "manifest_unavailable", "configuration requires the manifest", {
                    field: "kind",
                    reason: "kind refused by the server",
                }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "whatsapp");
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        expect(await within(modal).findByText("kind refused by the server")).toBeInTheDocument();
    });

    it("on 412 re-reads the version, keeps the choice and saves again on the current version", async () => {
        const user = userEvent.setup();
        let first = true;
        const { server, state } = serverWith([integration({ id: "int_1", version: 1 })], {
            onChange: () => {
                if (first) {
                    first = false;
                    state.items = state.items.map((item) =>
                        item.id === "int_1" ? { ...item, version: 5 } : item,
                    );
                    return apiError(412, "version_conflict", "version conflict", {
                        current_version: 5,
                        expected_version: 1,
                    });
                }
                const current = state.items.find((item) => item.id === "int_1")!;
                const changed = { ...current, status: "inactive", version: current.version + 1 };
                state.items = state.items.map((item) =>
                    item.id === "int_1" ? changed : item,
                );
                return { status: 200, body: changed };
            },
        });
        build();

        await chooseInMenu(user, "Actions for whatsapp (int_1)", "Edit");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.selectOptions(within(modal).getByLabelText(/Status/), "inactive");
        await user.click(within(modal).getByRole("button", { name: "Save changes" }));

        expect(await within(modal).findByText(/Outdated version/)).toBeInTheDocument();
        expect(within(modal).getByText(/\(now at version 5\)/)).toBeInTheDocument();
        expect(within(modal).getByLabelText(/Status/)).toHaveValue("inactive");

        await user.click(within(modal).getByRole("button", { name: "Save changes" }));

        await waitFor(() =>
            expect(server.callsFor("PATCH", `${LIST}/int_1`)).toHaveLength(2),
        );
        const second = server.callsFor("PATCH", `${LIST}/int_1`)[1]!;
        expect(second.headers["if-match"]).toBe("5");
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    });

    it("deletes with confirmation by kind and without force", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([integration({ id: "int_1" })]);
        build();

        await chooseInMenu(user, "Actions for whatsapp (int_1)", "Delete");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        const confirmAction = within(modal).getByRole("button", { name: "Delete integration" });
        expect(confirmAction).toBeDisabled();

        await user.type(within(modal).getByLabelText(/Type whatsapp/), "whatsapp");
        expect(confirmAction).toBeEnabled();
        await user.click(confirmAction);

        await waitFor(() =>
            expect(server.callsFor("DELETE", `${LIST}/int_1`)).toHaveLength(1),
        );
        const deletion = server.callsFor("DELETE", `${LIST}/int_1`)[0]!;
        expect(deletion.url).not.toContain("force");
        expect(
            await screen.findByText("No integrations on this assistant"),
        ).toBeInTheDocument();
    });
});

describe("Manifest form in the integration (HR-44e)", () => {
    it("draws the kind form from the manifest, with required and masked secret", async () => {
        const user = userEvent.setup();
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "eco");

        const sender = await within(modal).findByLabelText(/Sender name/);
        expect(sender).toHaveValue("");
        expect(within(modal).getByText(/Plugin “Echo \(example\)” configuration/)).toBeInTheDocument();
        const token = within(modal).getByLabelText(/Channel token/);
        expect(token).toHaveAttribute("type", "password");
        expect(token).toHaveValue("");
        expect(within(modal).getByLabelText(/Mode/)).toHaveValue("inverter");
        expect(sender).toBeRequired();
    });

    it("a kind with no manifest warns and creates with kind and status only", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "whatsapp");

        expect(await within(modal).findByText("This type has no form")).toBeInTheDocument();
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        expect(server.callsFor("POST", LIST)[0]!.body).toEqual({
            kind: "whatsapp",
            status: "active",
        });
    });

    it("sends config_json with the schema types and does not send a blank secret", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "sms");
        await user.type(await within(modal).findByLabelText(/Sender/), "5511999999999");
        await user.clear(within(modal).getByLabelText(/Attempts/));
        await user.type(within(modal).getByLabelText(/Attempts/), "4");
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        const send = server.callsFor("POST", LIST)[0]!;
        expect(send.body).toEqual({
            kind: "sms",
            status: "active",
            config_json: { sender: "5511999999999", attempts: 4 },
        });
    });

    it("sends the typed secret and the required one is demanded before calling the API", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([]);
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "eco");
        await user.type(await within(modal).findByLabelText(/Sender name/), "Store");
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        expect(await within(modal).findByText("enter the secret")).toBeInTheDocument();
        expect(server.callsFor("POST", LIST)).toHaveLength(0);

        await user.type(within(modal).getByLabelText(/Channel token/), "test-secret");
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        await waitFor(() => expect(server.callsFor("POST", LIST)).toHaveLength(1));
        const send = server.callsFor("POST", LIST)[0]!;
        expect(send.body).toEqual({
            kind: "eco",
            status: "active",
            config_json: { mode: "inverter", sender: "Store" },
            secrets: { token: "test-secret" },
        });
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        expect(screen.queryByText("test-secret")).not.toBeInTheDocument();
    });

    it("puts the API validation error on the field it points to", async () => {
        const user = userEvent.setup();
        serverWith([], {
            onCreate: () =>
                apiError(400, "validation_error", "invalid configuration", {
                    field: "config_json.sender",
                    reason: "needs at least 3 character(s)",
                }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "eco");
        await user.type(await within(modal).findByLabelText(/Sender name/), "Store");
        await user.type(within(modal).getByLabelText(/Channel token/), "key");
        await user.click(within(modal).getByRole("button", { name: "Create integration" }));

        expect(
            await within(modal).findByText("needs at least 3 character(s)"),
        ).toBeInTheDocument();
        expect(within(modal).getByLabelText(/Sender name/)).toHaveValue("Store");
    });

    it("on 412 re-reads the version and keeps the configuration and secret typed in this session", async () => {
        const user = userEvent.setup();
        let first = true;
        const { server, state } = serverWith(
            [
                integration({
                    id: "int_1",
                    kind: "eco",
                    version: 1,
                    has_secret: true,
                    configuration: { mode: "inverter", sender: "Antigo" },
                    secrets_filled: ["token"],
                }),
            ],
            {
                onChange: () => {
                    if (first) {
                        first = false;
                        state.items = state.items.map((item) =>
                            item.id === "int_1" ? { ...item, version: 5 } : item,
                        );
                        return apiError(412, "version_conflict", "version conflict", {
                            current_version: 5,
                            expected_version: 1,
                        });
                    }
                    const current = state.items.find((item) => item.id === "int_1")!;
                    const changed = { ...current, version: current.version + 1 };
                    state.items = state.items.map((item) =>
                        item.id === "int_1" ? changed : item,
                    );
                    return { status: 200, body: changed };
                },
            },
        );
        build();

        await chooseInMenu(user, "Actions for eco (int_1)", "Edit");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        const sender = await within(modal).findByLabelText(/Sender name/);
        expect(sender).toHaveValue("Antigo");
        await user.clear(sender);
        await user.type(sender, "New sender");
        await user.type(within(modal).getByLabelText(/Channel token/), "new-key");
        await user.click(within(modal).getByRole("button", { name: "Save changes" }));

        expect(await within(modal).findByText(/Outdated version/)).toBeInTheDocument();
        expect(within(modal).getByText(/\(now at version 5\)/)).toBeInTheDocument();
        expect(within(modal).getByLabelText(/Sender name/)).toHaveValue("New sender");
        expect(within(modal).getByLabelText(/Channel token/)).toHaveValue("new-key");

        await user.click(within(modal).getByRole("button", { name: "Save changes" }));
        await waitFor(() =>
            expect(server.callsFor("PATCH", `${LIST}/int_1`)).toHaveLength(2),
        );
        const second = server.callsFor("PATCH", `${LIST}/int_1`)[1]!;
        expect(second.headers["if-match"]).toBe("5");
        expect(second.body).toEqual({
            status: "active",
            config_json: { mode: "inverter", sender: "New sender" },
            secrets: { token: "new-key" },
        });
    });

    it("null filled_secrets says there is an unreadable secret and demands a new save", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([
            integration({
                id: "int_1",
                kind: "eco",
                has_secret: true,
                configuration: { mode: "inverter", sender: "Store" },
                secrets_filled: null,
            }),
        ]);
        build();

        await chooseInMenu(user, "Actions for eco (int_1)", "Edit");
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();

        expect(
            await within(modal).findByText(/server's current encryption key cannot read it/),
        ).toBeInTheDocument();
        expect(within(modal).getByText(/the screen cannot tell which fields are filled/)).toBeInTheDocument();

        await user.click(within(modal).getByRole("button", { name: "Save changes" }));
        expect(await within(modal).findByText("enter the secret")).toBeInTheDocument();
        expect(server.callsFor("PATCH", `${LIST}/int_1`)).toHaveLength(0);
    });

    it("a plugin that did not answer the handshake explains and does not let you save", async () => {
        const user = userEvent.setup();
        serverWith([], {
            onManifest: () => ({
                status: 503,
                body: {
                    code: "manifest_unavailable",
                    message: "the plugin of this kind did not answer the handshake",
                    details: { kind: "eco" },
                },
            }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Create first integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.type(within(modal).getByLabelText(/Integration type/), "eco");

        expect(
            await within(modal).findByText(/did not answer the handshake/),
        ).toBeInTheDocument();
        expect(within(modal).getByText(/code: manifest_unavailable/)).toBeInTheDocument();
        expect(within(modal).getByRole("button", { name: "Create integration" })).toBeDisabled();
    });
});

describe("WhatsApp panel (HR-44d)", () => {
    it("generates the QR with If-Match, draws the base64 and shows the round and the pairing code", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([
            integration({ id: "int_1", connection_state: "disconnected" }),
        ]);
        build();

        await user.click(await screen.findByRole("button", { name: "Connect / generate QR" }));

        const image = await screen.findByRole("img", { name: "WhatsApp pairing QR" });
        expect(image).toHaveAttribute("src", "data:image/png;base64,QR-FALSO-1");
        expect(screen.getByText("ABCD-1234")).toBeInTheDocument();
        expect(screen.getByText("QR round 1")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Generate another QR" })).toBeInTheDocument();

        const calls = server.callsFor("POST", "/whatsapp/qrcode");
        expect(calls).toHaveLength(1);
        expect(calls[0]!.headers["if-match"]).toBe("1");
        expect(calls[0]!.raw).toBeUndefined();
    });

    it("pairs by number when the operator types it and refuses a number out of format", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([
            integration({ id: "int_1", connection_state: "disconnected" }),
        ]);
        build();

        const field = await screen.findByLabelText(/WhatsApp number/);
        await user.type(field, "119");
        await user.click(screen.getByRole("button", { name: "Connect / generate QR" }));
        expect(
            await screen.findByText("use digits only, with country and area code (e.g. 5511999998888)"),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", "/whatsapp/qrcode")).toHaveLength(0);

        await user.clear(field);
        await user.type(field, "5511999998888");
        await user.click(screen.getByRole("button", { name: "Connect / generate QR" }));
        await waitFor(() =>
            expect(server.callsFor("POST", "/whatsapp/qrcode")).toHaveLength(1),
        );
        expect(server.callsFor("POST", "/whatsapp/qrcode")[0]!.body).toEqual({
            number: "5511999998888",
        });
    });

    it("shows \"device connected\" with no QR when the device is already paired", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", connection_state: "connected" })], {
            connected: true,
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Connect / generate QR" }));

        expect(await screen.findByText("Device connected")).toBeInTheDocument();
        expect(
            screen.queryByRole("img", { name: "WhatsApp pairing QR" }),
        ).not.toBeInTheDocument();
    });

    it("explains the 409 whatsapp_not_configured without breaking the tab", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", connection_state: "disconnected" })], {
            onQrcode: () => ({
                status: 409,
                body: {
                    code: "whatsapp_not_configured",
                    message:
                        "this integration does not have an Evolution instance declared in the server configuration",
                    details: { integration_id: "int_1" },
                },
            }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Connect / generate QR" }));

        expect(
            await screen.findByText(
                /This integration does not have an Evolution instance declared in the server configuration yet/,
            ),
        ).toBeInTheDocument();
        expect(screen.getByText("code: whatsapp_not_configured")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Check state" })).toBeInTheDocument();
        expect(screen.getAllByText("whatsapp").length).toBeGreaterThan(0);
    });

    it("shows the 503 evolution_unavailable with the tip and keeps the tab usable", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", connection_state: "disconnected" })], {
            onState: () => ({
                status: 503,
                body: {
                    code: "evolution_unavailable",
                    message:
                        "the server cannot reach WhatsApp: `EVOLUTION_API_KEY` is missing in the environment",
                    details: null,
                },
            }),
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Check state" }));

        expect(await screen.findByText(/`EVOLUTION\_API\_KEY` is missing in the environment/)).toBeInTheDocument();
        expect(
            screen.getByText(/is missing the Evolution key or the service is down/),
        ).toBeInTheDocument();
        expect(screen.getByText("code: evolution_unavailable")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Disconnect device" })).toBeInTheDocument();
    });

    it("updates the live state on check and shows the value in the list", async () => {
        const user = userEvent.setup();
        const { state, server } = serverWith([
            integration({ id: "int_1", connection_state: "disconnected" }),
        ]);
        build();

        expect((await screen.findAllByText("Disconnected")).length).toBeGreaterThan(0);
        state.opened = true;
        await user.click(screen.getByRole("button", { name: "Check state" }));

        await waitFor(() =>
            expect(screen.getAllByText("Connected").length).toBeGreaterThan(0),
        );
        expect(screen.getByText("Live state: connected.")).toBeInTheDocument();
        expect(server.callsFor("GET", "/whatsapp/state")).toHaveLength(1);
    });

    it("disconnects with confirmation, sends If-Match and returns the focus to the trigger", async () => {
        const user = userEvent.setup();
        const { server } = serverWith([integration({ id: "int_1", version: 3 })], {
            connected: true,
        });
        build();

        const trigger = await screen.findByRole("button", { name: "Disconnect device" });
        await user.click(trigger);
        await screen.findByRole("dialog");
        await waitForModalFocus();

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
        expect(trigger).toHaveFocus();

        await user.click(trigger);
        const confirmation = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(confirmation).getByRole("button", { name: "Disconnect" }));

        expect(
            await screen.findByText(/Device disconnected\. The integration remains registered/),
        ).toBeInTheDocument();
        const calls = server.callsFor("POST", "/whatsapp/disconnect");
        expect(calls).toHaveLength(1);
        expect(calls[0]!.headers["if-match"]).toBe("3");
        expect(screen.getAllByText("Disconnected").length).toBeGreaterThan(0);
        expect(
            screen.queryByRole("img", { name: "WhatsApp pairing QR" }),
        ).not.toBeInTheDocument();
    });

    it("on the disconnect 412 re-reads the version and keeps the panel usable", async () => {
        const user = userEvent.setup();
        let first = true;
        const { server, state } = serverWith([integration({ id: "int_1", version: 1 })], {
            connected: true,
            onDisconnect: () => {
                if (first) {
                    first = false;
                    state.items = state.items.map((item) =>
                        item.id === "int_1" ? { ...item, version: 5 } : item,
                    );
                    return {
                        status: 412,
                        body: {
                            code: "version_conflict",
                            message: "version conflict",
                            details: { current_version: 5, expected_version: 1 },
                        },
                    };
                }
                state.opened = false;
                state.items = state.items.map((item) =>
                    item.id === "int_1"
                        ? { ...item, connection_state: "disconnected", version: 6 }
                        : item,
                );
                return {
                    status: 200,
                    body: {
                        integration_id: "int_1",
                        instance: "loja",
                        connection_state: "disconnected",
                        disconnected: true,
                    },
                };
            },
        });
        build();

        await user.click(await screen.findByRole("button", { name: "Disconnect device" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(modal).getByRole("button", { name: "Disconnect" }));

        expect(await screen.findByText(/Someone else modified this integration/)).toBeInTheDocument();
        expect(screen.getByText(/\(now at version 5\)/)).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Disconnect device" }));
        const second = await screen.findByRole("dialog");
        await waitForModalFocus();
        await user.click(within(second).getByRole("button", { name: "Disconnect" }));

        await waitFor(() =>
            expect(server.callsFor("POST", "/whatsapp/disconnect")).toHaveLength(2),
        );
        expect(
            server.callsFor("POST", "/whatsapp/disconnect")[1]!.headers["if-match"],
        ).toBe("5");
    });

    it("translates the table, the WhatsApp panel and the modal on the locale switch", async () => {
        const user = userEvent.setup();
        serverWith([integration({ id: "int_1", kind: "whatsapp", connection_state: "disconnected" })]);
        build();

        expect(await screen.findByRole("table", { name: "Assistant integrations" })).toBeInTheDocument();

        act(() => {
            setLocale("en-US");
        });

        expect(await screen.findByRole("table", { name: "Assistant integrations" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New integration" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Connect / generate QR" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Check state" })).toBeInTheDocument();
        expect(screen.getByText("1 integration")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "New integration" }));
        const modal = await screen.findByRole("dialog");
        await waitForModalFocus();
        expect(within(modal).getByText("New integration")).toBeInTheDocument();
        expect(within(modal).getByRole("button", { name: "Create integration" })).toBeInTheDocument();
        setLocale("en-US");
    });
});
