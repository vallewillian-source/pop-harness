import { MemoryRouter } from "react-router-dom";
import { cleanup, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../i18n";
import { SessionProvider } from "../session/Session";
import { FakeServer } from "../testing/server";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../ui/config";
import { UiConfigProvider } from "../ui/UiConfigProvider";
import { PopFlowProvider, usePopFlow } from "./popFlow";

const TENANT_A = "tenant_a";
const TENANT_B = "tenant_b";
const ORG = "org_1";
const ENTRY = "/_pop-flow/assets/entry-abc.js";

function token(claims: Record<string, unknown>): string {
    const payload = window
        .btoa(JSON.stringify(claims))
        .replace(/\+/g, "-")
        .replace(/\//g, "_")
        .replace(/=+$/, "");
    return `eyJhbGciOiJFZERTQSIsImtpZCI6ImsxIn0.${payload}.c2ln`;
}

const TOKEN_A = token({ org_id: TENANT_A, sub: "usr_1", sid: "ses_1", jti: "boot" });
const TOKEN_A2 = token({ org_id: TENANT_A, sub: "usr_1", sid: "ses_1", jti: "switched" });
const TOKEN_B = token({ org_id: TENANT_B, sub: "usr_1", sid: "ses_1", jti: "foreign" });
const FLOW_TOKEN = token({ org_id: TENANT_A, sub: "usr_1", sid: "ses_1", jti: "flow" });

const HARNESS_A = {
    id: ORG,
    name: "Alpha",
    slug: "alpha",
    status: "active",
    external_tenant_id: TENANT_A,
};
const HARNESS_B = {
    id: "org_2",
    name: "Beta",
    slug: "beta",
    status: "active",
    external_tenant_id: TENANT_B,
};

const BOTH_MEMBERSHIPS = [
    { org_id: TENANT_A, name: "Alpha", roles: ["owner"] },
    { org_id: TENANT_B, name: "Beta", roles: ["viewer"] },
];

const CONFIG: UiConfig = {
    ...DEFAULT_UI_CONFIG,
    auth_mode: "external",
    pop_auth: true,
    pop_flow: true,
};

function humanAuth(accessToken: string) {
    return {
        access_token: accessToken,
        token_type: "Bearer",
        expires_in: 600,
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations: BOTH_MEMBERSHIPS,
        },
    };
}

function json(body: unknown, status = 200): {
    status: number;
    body: unknown;
    headers: Record<string, string>;
} {
    return { status, body, headers: { "content-type": "application/json" } };
}

function StatusProbe() {
    const flow = usePopFlow();
    return <p data-testid="status">{`${flow.status}:${flow.reason ?? ""}`}</p>;
}

beforeEach(() => {
    setLocale("en-US");
    window.sessionStorage.clear();
    window.localStorage.clear();
});

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
});

describe("POP Flow with a real session", () => {
    it("re-asserts the tab organization through the real refresh step and retries flow-access once", async () => {
        let refreshes = 0;
        let exchanges = 0;
        const server = new FakeServer()
            .respond("GET", "/admin/v1/ui-config", json(CONFIG))
            .respond("POST", "/v1/auth/refresh", () => {
                refreshes += 1;
                return json(humanAuth(refreshes === 1 ? TOKEN_A : TOKEN_B));
            })
            .respond("POST", "/v1/auth/switch-org", () =>
                json({ access_token: TOKEN_A2, token_type: "Bearer", expires_in: 600 }),
            )
            .respond("POST", "/v1/auth/flow-access", () => {
                exchanges += 1;
                if (exchanges === 1) {
                    return json({ code: "forbidden", message: "stale organization" }, 403);
                }
                return json({ access_token: FLOW_TOKEN, expires_in: 60 });
            })
            .respond("GET", "/_pop-flow/manifest.json", json({ abi: 1, entry: ENTRY, build_id: "build_1" }))
            .respond(
                "GET",
                `/v1/pop-flow/orgs/${TENANT_A}/capabilities`,
                json({ org_id: TENANT_A, status: "enabled", abi: 1, features: ["authoring"] }),
            )
            .respond("GET", "/admin/v1/orgs", (call) => {
                const authorization = call.headers["authorization"] ?? "";
                return json({
                    items: authorization.includes(TOKEN_B) ? [HARNESS_B] : [HARNESS_A],
                    next_cursor: null,
                });
            })
            .install();
        render(
            <UiConfigProvider initialConfig={CONFIG}>
                <MemoryRouter>
                    <SessionProvider>
                        <PopFlowProvider orgId={ORG}>
                            <StatusProbe />
                        </PopFlowProvider>
                    </SessionProvider>
                </MemoryRouter>
            </UiConfigProvider>,
        );

        await waitFor(() => {
            expect(screen.getByTestId("status")).toHaveTextContent("ready:");
        });
        expect(window.sessionStorage.getItem("poph-console.activeTenant")).toBe(TENANT_A);
        const switches = server.callsFor("POST", "/v1/auth/switch-org");
        expect(switches).toHaveLength(1);
        expect(switches[0]?.body).toEqual({ org_id: TENANT_A });
        expect(switches[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_B}`);
        const calls = server.callsFor("POST", "/v1/auth/flow-access");
        expect(calls).toHaveLength(2);
        expect(calls[0]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A}`);
        expect(calls[1]?.headers["authorization"]).toBe(`Bearer ${TOKEN_A2}`);
        expect(server.callsFor("POST", "/v1/auth/refresh")).toHaveLength(2);
    });
});
