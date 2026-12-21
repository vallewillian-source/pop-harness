import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import type { Org } from "../../api/client";
import type { McpActivity, McpSettings, McpToolset } from "../../api/mcp";
import type { AccessToken } from "../../api/tokens";
import { FakeServer, apiError } from "../../testing/server";
import { GuardChangesProvider } from "../GuardChanges";
import { CompanyMcpTab } from "./CompanyMcpTab";

const state = vi.hoisted(() => ({ canAdmin: true }));

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "poph_test",
            scope: "org",
            orgs: [],
            kind: "token",
            role: "admin",
            level: "admin",
            user: null,
        },
        canAdmin: state.canAdmin,
        canWrite: state.canAdmin,
        reloadOrgs: async () => undefined,
    }),
}));

const ORG = "org_1";
const ORG_RECORD = {
    id: ORG,
    name: "Aurora Clinic",
    slug: "aurora-clinic",
    status: "active",
    config: {},
    version: 1,
    created_at: 1,
    updated_at: 1,
} as Org;

const ENDPOINT = "https://harness.example.test/mcp";
const SECRET = "poph_tok_9_super_secret";

function toolset(overrides: Partial<McpToolset> & { id: string }): McpToolset {
    return {
        enabled: true,
        writes: false,
        flags: [],
        tools: 6,
        read_tools: 4,
        write_tools: 2,
        ...overrides,
    };
}

function settings(overrides: Partial<McpSettings> = {}): McpSettings {
    return {
        enabled: false,
        endpoint_url: ENDPOINT,
        external_actions: "confirm_when_supported",
        instance_enabled: true,
        limits: { max_upload_bytes: 10485760, rate_per_minute: 120, write_rate_per_minute: 30 },
        protocol_versions: ["2026-07-28", "2025-11-25"],
        server_version: "0.5.0",
        toolsets: [
            toolset({ id: "org", tools: 6, read_tools: 4, write_tools: 2, writes: true }),
            toolset({
                id: "inbox",
                tools: 18,
                read_tools: 6,
                write_tools: 12,
                flags: ["external", "destructive"],
            }),
            toolset({
                id: "agent_testing",
                enabled: false,
                tools: 5,
                read_tools: 3,
                write_tools: 2,
                flags: ["ai_cost"],
            }),
        ],
        version: 2,
        ...overrides,
    };
}

const ACTIVE_TOKEN: AccessToken = {
    id: "tok_1",
    org_id: ORG,
    label: "Claude",
    status: "active",
    created_at: 1_700_000_000_000,
    revoked_at: null,
    access_level: "read",
    audience: "mcp",
};

const ACTIVITY_ROW: McpActivity = {
    id: "aud_1",
    action: "mcp.tool_call",
    actor_id: "tok_1",
    actor_kind: "admin_token",
    created_at: 1_700_000_000_000,
    duration_ms: 12,
    entity: "mcp_tool",
    entity_id: "org_get",
    http_status: 200,
    key_label: "Claude",
    outcome: "success",
    tool: "org_get",
};

function savedSettings(base: McpSettings, body: unknown, version: number): McpSettings {
    const update = body as {
        enabled: boolean;
        external_actions: string;
        toolsets: { id: string; enabled: boolean; writes?: boolean }[];
    };
    const saved = new Map(update.toolsets.map((entry) => [entry.id, entry]));
    return {
        ...base,
        enabled: update.enabled,
        external_actions: update.external_actions,
        toolsets: base.toolsets.map((entry) => {
            const next = saved.get(entry.id);
            const enabled = next?.enabled ?? entry.enabled;
            const writes = enabled && (next?.writes ?? entry.writes);
            return { ...entry, enabled, writes };
        }),
        version,
    };
}

function baseServer(
    settingsBody: McpSettings,
    options: { tokens?: AccessToken[]; activity?: McpActivity[] } = {},
): FakeServer {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, {
            status: 200,
            body: { items: options.activity ?? [], next_cursor: null },
        })
        .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, { status: 200, body: settingsBody })
        .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, {
            status: 200,
            body: { items: options.tokens ?? [], next_cursor: null },
        });
}

function stubClipboard(): ReturnType<typeof vi.fn> {
    const writeText = vi.fn(async (_value: string) => undefined);
    Object.defineProperty(navigator, "clipboard", {
        value: { writeText },
        configurable: true,
    });
    return writeText;
}

function renderTab() {
    return render(
        <MemoryRouter>
            <GuardChangesProvider>
                <CompanyMcpTab org={ORG_RECORD} />
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

async function renderReady() {
    renderTab();
    await screen.findByRole("heading", { name: "Status" });
}

beforeEach(() => {
    state.canAdmin = true;
});

afterEach(() => {
    vi.unstubAllGlobals();
    Reflect.deleteProperty(navigator, "clipboard");
    state.canAdmin = true;
});

describe("CompanyMcpTab status", () => {
    it("shows the saved status, endpoint, protocol versions and server version and copies the URL", async () => {
        const user = userEvent.setup();
        const writeText = stubClipboard();
        baseServer(settings({ enabled: true, version: 3 })).install();
        await renderReady();

        const status = screen.getByRole("region", { name: "Status" });
        expect(within(status).getByText("Enabled")).toBeInTheDocument();
        expect(within(status).getByText(ENDPOINT)).toBeInTheDocument();
        expect(within(status).getByText("2026-07-28")).toBeInTheDocument();
        expect(within(status).getByText("2025-11-25")).toBeInTheDocument();
        expect(within(status).getByText("0.5.0")).toBeInTheDocument();

        await user.click(within(status).getByRole("button", { name: "Copy URL" }));
        expect(writeText).toHaveBeenCalledWith(ENDPOINT);
        expect(await screen.findByText("Endpoint URL copied")).toBeInTheDocument();
    });

    it("shows the instance-disabled banner and indicator when the installation disables MCP", async () => {
        baseServer(settings({ instance_enabled: false })).install();
        await renderReady();

        expect(screen.getByText("MCP is disabled on this instance")).toBeInTheDocument();
        expect(screen.getByText("Instance disabled")).toBeInTheDocument();
        expect(
            screen.getByRole("switch", { name: /Enable MCP for this organization/ }),
        ).toBeDisabled();
    });

    it("shows the forbidden banner and hides save and key actions for a non-admin", async () => {
        state.canAdmin = false;
        baseServer(settings(), { tokens: [ACTIVE_TOKEN] }).install();
        await renderReady();

        expect(
            screen.getByText("Only an organization admin can manage MCP settings and keys."),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Save changes" })).toBeNull();
        expect(screen.queryByRole("button", { name: "New key" })).toBeNull();
        expect(
            screen.getByRole("switch", { name: /Enable MCP for this organization/ }),
        ).toBeDisabled();
        expect(
            screen.getByRole("switch", { name: "Allow writes for Inbox" }),
        ).toBeDisabled();
    });
});

describe("CompanyMcpTab settings save", () => {
    it("toggles MCP, saves with the read version and shows the saved state", async () => {
        const server = baseServer(settings());
        server.respond("PUT", `/admin/v1/orgs/${ORG}/mcp`, (call) => ({
            status: 200,
            body: savedSettings(settings(), call.body, 3),
        }));
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const save = screen.getByRole("button", { name: "Save changes" });
        expect(save).toBeDisabled();
        await user.click(
            screen.getByRole("switch", { name: /Enable MCP for this organization/ }),
        );
        expect(save).toBeEnabled();
        await user.click(save);

        await waitFor(() => {
            expect(server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)).toHaveLength(1);
        });
        const body = server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)[0]?.body;
        expect(body).toEqual({
            enabled: true,
            external_actions: "confirm_when_supported",
            toolsets: [
                { id: "org", enabled: true, writes: true },
                { id: "inbox", enabled: true, writes: false },
                { id: "agent_testing", enabled: false, writes: false },
            ],
            version: 2,
        });
        expect(await screen.findByText("MCP settings saved")).toBeInTheDocument();
        expect(
            within(screen.getByRole("region", { name: "Status" })).getByText("Enabled"),
        ).toBeInTheDocument();
    });

    it("shows the 409 conflict banner and reloads the current version", async () => {
        let reads = 0;
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, () => {
                reads += 1;
                return {
                    status: 200,
                    body: settings({ version: reads === 1 ? 2 : 5 }),
                };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("PUT", `/admin/v1/orgs/${ORG}/mcp`, () => ({
                status: 409,
                body: {
                    code: "version_conflict",
                    message: "the MCP settings changed since the read",
                    details: { expected_version: 2, current_version: 5 },
                },
            }));
        server.install();
        await renderReady();
        const user = userEvent.setup();

        await user.click(
            screen.getByRole("switch", { name: /Enable MCP for this organization/ }),
        );
        await user.click(screen.getByRole("button", { name: "Save changes" }));
        expect(
            await screen.findByText("Settings changed while you were editing"),
        ).toBeInTheDocument();
        expect(
            screen.getByText(/Another person saved MCP settings before you\. Current version: v5\./),
        ).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Reload" }));
        await waitFor(() => {
            expect(reads).toBe(2);
        });
        expect(
            screen.queryByText("Settings changed while you were editing"),
        ).toBeNull();
        expect(
            screen.getByRole("switch", { name: /Enable MCP for this organization/ }),
        ).toBeChecked();

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => {
            expect(server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)).toHaveLength(2);
        });
        const second = server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)[1]?.body as Record<
            string,
            unknown
        >;
        expect(second["version"]).toBe(5);
        expect(second["enabled"]).toBe(true);
    });

    it("renders toolset counts and flag chips and saves a toggled toolset", async () => {
        const server = baseServer(settings());
        server.respond("PUT", `/admin/v1/orgs/${ORG}/mcp`, (call) => ({
            status: 200,
            body: savedSettings(settings(), call.body, 3),
        }));
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const toolsets = screen.getByRole("region", { name: "Toolsets" });
        const inbox = toolsets.querySelector('[data-toolset="inbox"]') as HTMLElement;
        expect(within(inbox).getByText("6 read · 12 write")).toBeInTheDocument();
        expect(within(inbox).getByText("Sends to customers")).toBeInTheDocument();
        expect(within(inbox).getByText("Destructive")).toBeInTheDocument();
        const testing = toolsets.querySelector('[data-toolset="agent_testing"]') as HTMLElement;
        expect(within(testing).getByText("May incur model cost")).toBeInTheDocument();

        await user.click(within(testing).getByRole("switch", { name: "Toggle Agent testing" }));
        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => {
            expect(server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)).toHaveLength(1);
        });
        const toolsetsBody = (
            server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)[0]?.body as {
                toolsets: { id: string; enabled: boolean; writes: boolean }[];
            }
        ).toolsets;
        expect(toolsetsBody).toEqual([
            { id: "org", enabled: true, writes: true },
            { id: "inbox", enabled: true, writes: false },
            { id: "agent_testing", enabled: true, writes: false },
        ]);
    });

    it("shows the writes switch only for enabled toolsets with write tools and saves a toggled writes value", async () => {
        const base = settings({
            toolsets: [
                toolset({ id: "org", writes: true }),
                toolset({
                    id: "inbox",
                    tools: 18,
                    read_tools: 6,
                    write_tools: 12,
                    flags: ["external", "destructive"],
                }),
                toolset({
                    id: "agent_testing",
                    enabled: false,
                    tools: 5,
                    read_tools: 3,
                    write_tools: 2,
                    flags: ["ai_cost"],
                }),
                toolset({ id: "analytics", tools: 4, read_tools: 4, write_tools: 0 }),
            ],
        });
        const server = baseServer(base);
        server.respond("PUT", `/admin/v1/orgs/${ORG}/mcp`, (call) => ({
            status: 200,
            body: savedSettings(base, call.body, 3),
        }));
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const toolsets = screen.getByRole("region", { name: "Toolsets" });
        const org = toolsets.querySelector('[data-toolset="org"]') as HTMLElement;
        const inbox = toolsets.querySelector('[data-toolset="inbox"]') as HTMLElement;
        const testing = toolsets.querySelector('[data-toolset="agent_testing"]') as HTMLElement;
        const analytics = toolsets.querySelector('[data-toolset="analytics"]') as HTMLElement;
        expect(
            within(org).getByRole("switch", { name: "Allow writes for Organization" }),
        ).toBeChecked();
        const inboxWrites = within(inbox).getByRole("switch", { name: "Allow writes for Inbox" });
        expect(inboxWrites).not.toBeChecked();
        expect(within(inbox).getByText("Allow writes")).toBeInTheDocument();
        expect(
            within(inbox).getByText(
                "Enables write tools that send to customers or change data.",
            ),
        ).toBeInTheDocument();
        expect(within(testing).queryByRole("switch", { name: /Allow writes/ })).toBeNull();
        expect(within(analytics).queryByRole("switch", { name: /Allow writes/ })).toBeNull();
        expect(screen.getByRole("button", { name: "Save changes" })).toBeDisabled();

        await user.click(inboxWrites);
        expect(inboxWrites).toBeChecked();
        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => {
            expect(server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)).toHaveLength(1);
        });
        const body = server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)[0]?.body as {
            toolsets: { id: string; enabled: boolean; writes: boolean }[];
        };
        expect(body.toolsets).toEqual([
            { id: "org", enabled: true, writes: true },
            { id: "inbox", enabled: true, writes: true },
            { id: "agent_testing", enabled: false, writes: false },
            { id: "analytics", enabled: true, writes: false },
        ]);
        await waitFor(() => {
            expect(
                within(toolsets).getByRole("switch", { name: "Allow writes for Inbox" }),
            ).toBeChecked();
        });
    });

    it("hides the writes switch and saves writes false when a toolset is disabled", async () => {
        const base = settings({
            toolsets: [
                toolset({ id: "org", writes: true }),
                toolset({
                    id: "inbox",
                    enabled: true,
                    writes: true,
                    tools: 18,
                    read_tools: 6,
                    write_tools: 12,
                    flags: ["external", "destructive"],
                }),
                toolset({
                    id: "agent_testing",
                    enabled: false,
                    tools: 5,
                    read_tools: 3,
                    write_tools: 2,
                    flags: ["ai_cost"],
                }),
            ],
        });
        const server = baseServer(base);
        server.respond("PUT", `/admin/v1/orgs/${ORG}/mcp`, (call) => ({
            status: 200,
            body: savedSettings(base, call.body, 3),
        }));
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const toolsets = screen.getByRole("region", { name: "Toolsets" });
        const inbox = toolsets.querySelector('[data-toolset="inbox"]') as HTMLElement;
        expect(
            within(inbox).getByRole("switch", { name: "Allow writes for Inbox" }),
        ).toBeChecked();

        await user.click(within(inbox).getByRole("switch", { name: "Toggle Inbox" }));
        expect(within(inbox).queryByRole("switch", { name: /Allow writes/ })).toBeNull();
        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => {
            expect(server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)).toHaveLength(1);
        });
        const body = server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)[0]?.body as {
            toolsets: { id: string; enabled: boolean; writes: boolean }[];
        };
        expect(body.toolsets).toEqual([
            { id: "org", enabled: true, writes: true },
            { id: "inbox", enabled: false, writes: false },
            { id: "agent_testing", enabled: false, writes: false },
        ]);
        await waitFor(() => {
            expect(
                within(toolsets).queryByRole("switch", { name: "Allow writes for Inbox" }),
            ).toBeNull();
        });
    });

    it("changes the external action policy and shows rate limits read-only", async () => {
        const server = baseServer(settings());
        server.respond("PUT", `/admin/v1/orgs/${ORG}/mcp`, (call) => ({
            status: 200,
            body: savedSettings(settings(), call.body, 3),
        }));
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const safety = screen.getByRole("region", { name: "Safety" });
        expect(within(safety).getByText("120")).toBeInTheDocument();
        expect(within(safety).getByText("30")).toBeInTheDocument();
        expect(within(safety).getByText("10 MB")).toBeInTheDocument();

        await user.click(within(safety).getByRole("radio", { name: /^Always confirm/ }));
        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => {
            expect(server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)).toHaveLength(1);
        });
        expect(
            (server.callsFor("PUT", `/admin/v1/orgs/${ORG}/mcp`)[0]?.body as Record<string, unknown>)[
                "external_actions"
            ],
        ).toBe("always_confirm");
    });
});

describe("CompanyMcpTab keys", () => {
    it("creates an MCP key with a level, reveals the secret once and clears it when the modal closes", async () => {
        const user = userEvent.setup();
        const writeText = stubClipboard();
        const server = baseServer(settings());
        server.respond("POST", `/admin/v1/orgs/${ORG}/tokens`, {
            status: 201,
            body: {
                token: { ...ACTIVE_TOKEN, id: "tok_9", label: "Claude Code", access_level: "write" },
                value: SECRET,
            },
        });
        server.install();
        await renderReady();

        const keys = screen.getByRole("region", { name: "MCP keys" });
        await user.click(within(keys).getAllByRole("button", { name: "New key" })[0]!);
        const dialog = await screen.findByRole("dialog", { name: "Create MCP key" });
        await user.type(within(dialog).getByRole("textbox", { name: "Key name" }), "Claude Code");
        await user.click(within(dialog).getByRole("radio", { name: /^Write/ }));
        await user.click(within(dialog).getByRole("button", { name: "Create key" }));

        const reveal = await screen.findByRole("dialog", { name: "MCP key created" });
        expect(within(reveal).getByText(SECRET)).toBeInTheDocument();
        const call = server.callsFor("POST", `/admin/v1/orgs/${ORG}/tokens`)[0];
        expect(call?.body).toEqual({
            label: "Claude Code",
            access_level: "write",
            audience: "mcp",
        });

        await user.click(within(reveal).getByRole("button", { name: "Copy setup with key" }));
        expect(writeText).toHaveBeenLastCalledWith(expect.stringContaining(`Bearer ${SECRET}`));
        expect(writeText).toHaveBeenLastCalledWith(expect.stringContaining(ENDPOINT));

        await user.click(within(reveal).getByRole("button", { name: "I stored it" }));
        await waitFor(() => {
            expect(screen.queryByRole("dialog", { name: "MCP key created" })).toBeNull();
        });
        expect(screen.queryByText(SECRET)).toBeNull();
        expect(document.body.textContent ?? "").not.toContain(SECRET);
        expect(within(keys).getByText("Claude Code")).toBeInTheDocument();
    });

    it("revokes a key only after the confirmation dialog", async () => {
        let revoked = false;
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, { status: 200, body: settings() })
            .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, () => ({
                status: 200,
                body: {
                    items: [
                        {
                            ...ACTIVE_TOKEN,
                            status: revoked ? "revoked" : "active",
                            revoked_at: revoked ? 1_700_000_100_000 : null,
                        },
                    ],
                    next_cursor: null,
                },
            }))
            .respond("DELETE", `/admin/v1/orgs/${ORG}/tokens/tok_1`, () => {
                revoked = true;
                return { status: 204 };
            });
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const keys = screen.getByRole("region", { name: "MCP keys" });
        await user.click(await within(keys).findByRole("button", { name: "Revoke" }));
        expect(server.callsFor("DELETE", `/admin/v1/orgs/${ORG}/tokens/tok_1`)).toHaveLength(0);
        const dialog = await screen.findByRole("dialog", { name: "Revoke MCP key?" });
        await user.click(within(dialog).getByRole("button", { name: "Revoke key" }));

        await waitFor(() => {
            expect(server.callsFor("DELETE", `/admin/v1/orgs/${ORG}/tokens/tok_1`)).toHaveLength(1);
        });
        expect(await screen.findByText("MCP key revoked")).toBeInTheDocument();
        expect(await within(keys).findByText("Revoked")).toBeInTheDocument();
    });

    it("shows the keys empty state and retries after an error", async () => {
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, { status: 200, body: settings() })
            .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, () => {
                attempts += 1;
                return attempts === 1
                    ? apiError(500, "internal", "database unavailable")
                    : { status: 200, body: { items: [], next_cursor: null } };
            });
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const keys = screen.getByRole("region", { name: "MCP keys" });
        expect(
            await within(keys).findByText("Could not load MCP keys"),
        ).toBeInTheDocument();
        await user.click(within(keys).getByRole("button", { name: "Try again" }));
        expect(await within(keys).findByText("No MCP keys yet")).toBeInTheDocument();
        expect(attempts).toBe(2);
    });
});

describe("CompanyMcpTab connect and activity", () => {
    it("shows client tabs with token placeholders and the docs link", async () => {
        baseServer(settings()).install();
        await renderReady();
        const user = userEvent.setup();

        const connect = screen.getByRole("region", { name: "Connect a client" });
        expect(within(connect).getByText(/Authorization: Bearer \$\{POPH_MCP_TOKEN\}/)).toBeInTheDocument();
        const docs = within(connect).getByRole("link", { name: "Open the MCP guide" });
        expect(docs).toHaveAttribute(
            "href",
            "https://github.com/vallewillian-source/pop-harness/blob/main/docs/guides/mcp.md",
        );
        expect(docs).toHaveAttribute("target", "_blank");

        await user.click(within(connect).getByRole("tab", { name: "Codex" }));
        expect(within(connect).getByText(/\[mcp_servers\.pop-harness\]/)).toBeInTheDocument();
        expect(within(connect).getByText(/bearer_token_env_var = "POPH_MCP_TOKEN"/)).toBeInTheDocument();
        expect(connect.textContent ?? "").not.toContain(SECRET);
    });

    it("shows the activity empty state, then lists rows and refreshes", async () => {
        let loads = 0;
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, () => {
                loads += 1;
                return {
                    status: 200,
                    body: { items: loads === 1 ? [] : [ACTIVITY_ROW], next_cursor: null },
                };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, { status: 200, body: settings() })
            .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, {
                status: 200,
                body: { items: [], next_cursor: null },
            });
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const activity = screen.getByRole("region", { name: "Recent activity" });
        expect(await within(activity).findByText("No MCP calls yet")).toBeInTheDocument();
        await user.click(within(activity).getByRole("button", { name: "Refresh" }));
        expect(await within(activity).findByText("org_get")).toBeInTheDocument();
        expect(within(activity).getByText("Claude")).toBeInTheDocument();
        expect(within(activity).getByText("Success")).toBeInTheDocument();
        expect(within(activity).getByText("200")).toBeInTheDocument();
        expect(loads).toBe(2);
    });

    it("shows the activity error and retries", async () => {
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, () => {
                attempts += 1;
                return attempts === 1
                    ? apiError(503, "unavailable", "offline")
                    : {
                          status: 200,
                          body: { items: [ACTIVITY_ROW], next_cursor: null },
                      };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, { status: 200, body: settings() })
            .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, {
                status: 200,
                body: { items: [], next_cursor: null },
            });
        server.install();
        await renderReady();
        const user = userEvent.setup();

        const activity = screen.getByRole("region", { name: "Recent activity" });
        expect(
            await within(activity).findByText("Could not load activity"),
        ).toBeInTheDocument();
        await user.click(within(activity).getByRole("button", { name: "Try again" }));
        expect(await within(activity).findByText("org_get")).toBeInTheDocument();
        expect(attempts).toBe(2);
    });

    it("retries the settings load after an error", async () => {
        let attempts = 0;
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp/activity`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/mcp`, () => {
                attempts += 1;
                return attempts === 1
                    ? apiError(500, "internal", "database unavailable")
                    : { status: 200, body: settings() };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/tokens`, {
                status: 200,
                body: { items: [], next_cursor: null },
            });
        server.install();
        renderTab();
        const user = userEvent.setup();

        expect(
            await screen.findByText("Could not load MCP settings"),
        ).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Try again" }));
        expect(await screen.findByRole("heading", { name: "Status" })).toBeInTheDocument();
        expect(attempts).toBe(2);
    });
});

describe("CompanyMcpTab portrait layout", () => {
    it("uses the narrow single-column layout at 390 pixels", async () => {
        Object.defineProperty(window, "innerWidth", { value: 390, configurable: true });
        vi.stubGlobal("matchMedia", (query: string) => ({
            matches: query.includes("max-width: 780px"),
            media: query,
            addEventListener: () => undefined,
            removeEventListener: () => undefined,
        }));
        baseServer(settings(), { tokens: [ACTIVE_TOKEN], activity: [ACTIVITY_ROW] }).install();
        const { container } = renderTab();
        await screen.findByRole("heading", { name: "Status" });

        const root = container.querySelector(".poph-mcp");
        expect(root).not.toBeNull();
        expect(root?.getAttribute("data-layout")).toBe("narrow");
        await waitFor(() => {
            expect(container.querySelectorAll("[data-key-id]")).toHaveLength(1);
        });
        expect(await screen.findByText("org_get")).toBeInTheDocument();
        await waitFor(() => {
            expect(container.querySelectorAll("[data-activity-id]")).toHaveLength(1);
        });
        expect(container.querySelectorAll("table")).toHaveLength(0);
    });
});
