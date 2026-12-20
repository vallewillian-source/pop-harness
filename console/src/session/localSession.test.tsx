import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { getToken, setToken } from "../api/client";
import { translate } from "../i18n";
import type { ConsoleHostBridge } from "../notifications/capability";
import { TokenLogin } from "../screens/auth/TokenLogin";
import { FakeServer } from "../testing/server";
import { ThemeProvider } from "../ui/theme";
import { SessionProvider, useSession } from "./Session";
import {
    LOCAL_SIGN_OUT_KEY,
    clearExplicitSignOut,
    hasExplicitSignOut,
    markExplicitSignOut,
    readLocalSessionHost,
    requestLocalSessionToken,
    type LocalSessionStorage,
} from "./localSession";

const LOCAL_TOKEN = "pophg_local_desktop_test";
const MANUAL_TOKEN = "pophg_manual_desktop_test";

const ORGS = [
    { id: "org_1", name: "Old Market", slug: "old-market", status: "active" },
];

function Probe() {
    const { session, booting, signOut } = useSession();
    return (
        <>
            <output data-testid="probe">
                {booting ? "booting" : session === null ? "none" : `${session.kind}:${session.scope}`}
            </output>
            <button type="button" onClick={() => signOut()}>
                sign out
            </button>
        </>
    );
}

function build() {
    return render(
        <MemoryRouter initialEntries={["/login"]}>
            <ThemeProvider>
                <SessionProvider>
                    <Probe />
                    <Routes>
                        <Route path="/login" element={<TokenLogin />} />
                        <Route path="/orgs" element={<p>organization list</p>} />
                        <Route path="/orgs/:orgId" element={<p>organization panel</p>} />
                    </Routes>
                </SessionProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function serveOrgs(status = 200) {
    return new FakeServer()
        .respond("POST", "/v1/auth/refresh", {
            status: 401,
            body: { error: "invalid authentication" },
        })
        .respond("GET", "/admin/v1/orgs", {
            status,
            body: status === 200 ? { items: ORGS, next_cursor: null } : { error: "unauthorized" },
        })
        .install();
}

function installHost(
    version: ConsoleHostBridge["version"],
    localSession: () => Promise<{ token: string } | null> = async () => ({ token: LOCAL_TOKEN }),
) {
    const spy = vi.fn(localSession);
    const host: ConsoleHostBridge = {
        version,
        isSupported: async () => true,
        notify: async () => true,
        onActivate: () => () => undefined,
        localSession: spy,
    };
    vi.stubGlobal("consoleHost", host);
    return spy;
}

function memoryStorage(): LocalSessionStorage {
    const data = new Map<string, string>();
    return {
        getItem: (key) => data.get(key) ?? null,
        setItem: (key, value) => {
            data.set(key, value);
        },
        removeItem: (key) => {
            data.delete(key);
        },
    };
}

function tokenHeading() {
    return screen.findByRole("heading", {
        level: 1,
        name: translate("login.tokenScreenTitle"),
    });
}

afterEach(() => {
    vi.unstubAllGlobals();
    setToken(null);
    window.sessionStorage.clear();
    window.localStorage.clear();
});

describe("local session helpers", () => {
    it("accepts only version 2 hosts with a callable localSession", () => {
        const localSession = async () => ({ token: LOCAL_TOKEN });
        expect(readLocalSessionHost({ consoleHost: { version: 2, localSession } })).not.toBeNull();
        expect(readLocalSessionHost({ consoleHost: { version: 1, localSession } })).toBeNull();
        expect(readLocalSessionHost({ consoleHost: { version: 2 } })).toBeNull();
        expect(readLocalSessionHost({ consoleHost: null })).toBeNull();
        expect(readLocalSessionHost({})).toBeNull();
    });

    it("returns the token for a version 2 host and null for the rest", async () => {
        const storage = memoryStorage();
        const host = {
            version: 2,
            localSession: async () => ({ token: ` ${LOCAL_TOKEN} ` }),
        };
        await expect(requestLocalSessionToken({ consoleHost: host }, storage)).resolves.toBe(
            LOCAL_TOKEN,
        );
        await expect(
            requestLocalSessionToken(
                { consoleHost: { version: 1, localSession: async () => ({ token: LOCAL_TOKEN }) } },
                storage,
            ),
        ).resolves.toBeNull();
        await expect(
            requestLocalSessionToken(
                { consoleHost: { version: 2, localSession: async () => null } },
                storage,
            ),
        ).resolves.toBeNull();
        await expect(
            requestLocalSessionToken(
                {
                    consoleHost: {
                        version: 2,
                        localSession: async () => {
                            throw new Error("denied");
                        },
                    },
                },
                storage,
            ),
        ).resolves.toBeNull();
        await expect(
            requestLocalSessionToken(
                { consoleHost: { version: 2, localSession: async () => ({ token: "   " }) } },
                storage,
            ),
        ).resolves.toBeNull();
    });

    it("skips the host when the tab has an explicit sign-out flag", async () => {
        const storage = memoryStorage();
        markExplicitSignOut(storage);
        const localSession = vi.fn(async () => ({ token: LOCAL_TOKEN }));
        const scope = { consoleHost: { version: 2, localSession } };
        await expect(requestLocalSessionToken(scope, storage)).resolves.toBeNull();
        expect(localSession).not.toHaveBeenCalled();
        clearExplicitSignOut(storage);
        expect(hasExplicitSignOut(storage)).toBe(false);
        await expect(requestLocalSessionToken(scope, storage)).resolves.toBe(LOCAL_TOKEN);
    });
});

describe("Console local session auto sign-in", () => {
    it("signs in automatically with the managed local token as a token session", async () => {
        const server = serveOrgs();
        const localSession = installHost(2);
        build();

        expect(await screen.findByText("token:global")).toBeInTheDocument();
        expect(localSession).toHaveBeenCalledTimes(1);
        expect(getToken()).toBe(LOCAL_TOKEN);
        const orgCalls = server.callsFor("GET", "/admin/v1/orgs");
        expect(orgCalls).toHaveLength(1);
        expect(orgCalls[0]?.headers["authorization"]).toBe(`Bearer ${LOCAL_TOKEN}`);
        const recorded = JSON.parse(window.sessionStorage.getItem("poph-console.sessao") ?? "{}");
        expect(recorded.kind).toBe("token");
    });

    it("shows the normal login when the host returns no local session", async () => {
        serveOrgs();
        const localSession = installHost(2, async () => null);
        build();

        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(localSession).toHaveBeenCalledTimes(1);
        expect(await tokenHeading()).toBeInTheDocument();
        expect(getToken()).toBeNull();
    });

    it("ignores a version 1 host even when it exposes localSession", async () => {
        const server = serveOrgs();
        const localSession = installHost(1);
        build();

        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(localSession).not.toHaveBeenCalled();
        expect(await tokenHeading()).toBeInTheDocument();
        expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(0);
    });

    it("keeps browsers without a console host on the normal login", async () => {
        serveOrgs();
        vi.stubGlobal("consoleHost", undefined);
        build();

        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(await tokenHeading()).toBeInTheDocument();
        expect(getToken()).toBeNull();
    });

    it("falls back to the normal login when the local token is refused", async () => {
        const server = serveOrgs(401);
        const localSession = installHost(2);
        build();

        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(localSession).toHaveBeenCalledTimes(1);
        expect(server.callsFor("GET", "/admin/v1/orgs")).toHaveLength(1);
        expect(getToken()).toBeNull();
        expect(window.sessionStorage.getItem("poph-console.sessao")).toBeNull();
        expect(await tokenHeading()).toBeInTheDocument();
    });

    it("does not call the host when a token session is already stored in the tab", async () => {
        window.sessionStorage.setItem(
            "poph-console.sessao",
            JSON.stringify({
                token: LOCAL_TOKEN,
                scope: "org",
                orgs: ORGS,
                kind: "token",
                role: null,
                level: "admin",
                user: null,
            }),
        );
        serveOrgs();
        const localSession = installHost(2);
        build();

        expect(await screen.findByText("token:org")).toBeInTheDocument();
        expect(localSession).not.toHaveBeenCalled();
    });

    it("does not auto sign in after an explicit sign-out in this tab", async () => {
        serveOrgs();
        const localSession = installHost(2);
        const first = build();

        expect(await screen.findByText("token:global")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "sign out" }));
        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(window.sessionStorage.getItem(LOCAL_SIGN_OUT_KEY)).not.toBeNull();
        expect(getToken()).toBeNull();
        first.unmount();

        build();
        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        expect(localSession).toHaveBeenCalledTimes(1);
        expect(await tokenHeading()).toBeInTheDocument();
    });

    it("clears the explicit sign-out flag after a manual token sign-in", async () => {
        serveOrgs();
        installHost(2, async () => null);
        markExplicitSignOut(window.sessionStorage);
        build();

        await waitFor(() => expect(screen.getByTestId("probe")).toHaveTextContent("none"));
        await userEvent.type(
            screen.getByLabelText(translate("login.tokenInstallLabel")),
            MANUAL_TOKEN,
        );
        await userEvent.click(screen.getByRole("button", { name: translate("login.tokenSubmit") }));

        expect(await screen.findByText("token:global")).toBeInTheDocument();
        expect(window.sessionStorage.getItem(LOCAL_SIGN_OUT_KEY)).toBeNull();
    });
});
