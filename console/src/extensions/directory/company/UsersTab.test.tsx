import { cleanup, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { Org } from "../../../api/client";
import type { Integration } from "../../../api/integrations";
import { CompanyHeader } from "../../../components/company/CompanyHeader";
import { forceLocale } from "../../../i18n";
import { directoryCompany as enUS } from "../../../i18n/en-US/directoryCompany";
import { directoryCompany as ptBR } from "../../../i18n/pt-BR/directoryCompany";
import { FakeServer, apiError } from "../../../testing/server";
import {
    DIRECTORY_USERS_TAB_ID,
    UsersTab,
    directoryUsersTabLabel,
} from "./UsersTab";
import type {
    DepartmentMembership,
    DirectoryDepartment,
    DirectoryInvitation,
    DirectoryMember,
    DirectorySnapshot,
} from "./api";

const ORG = "org_alpha";

const sessionState = vi.hoisted(() => ({
    value: {
        session: {
            token: "pop_token",
            scope: "org" as const,
            orgs: [],
            kind: "human" as const,
            role: "owner" as const,
            level: "admin" as const,
            user: {
                id: "usr_owner",
                email: "owner@example.com",
                display_name: "Owner",
                organizations: [
                    { org_id: "org_alpha", name: "Alpha", roles: ["owner"] },
                ],
            },
        },
    },
}));

vi.mock("../../../session/Session", () => ({
    useSession: () => sessionState.value,
}));

function setSession(
    roles: string[],
    id = "usr_owner",
    email = "owner@example.com",
): void {
    sessionState.value = {
        session: {
            token: "pop_token",
            scope: "org",
            orgs: [],
            kind: "human",
            role: roles.includes("owner") ? "owner" : "admin",
            level: roles.includes("owner") || roles.includes("admin") ? "admin" : "read",
            user: {
                id,
                email,
                display_name: "Signed in",
                organizations: [{ org_id: ORG, name: "Alpha", roles }],
            },
        },
    } as typeof sessionState.value;
}

const DAY = 86_400_000;

function member(
    id: string,
    name: string,
    email: string,
    roles: string[],
    version = "2026-01-01T00:00:00Z",
): DirectoryMember {
    return { id, name, email, roles, status: "active", version };
}

const OWNER = member("usr_owner", "Alice", "alice@example.com", ["owner"]);
const BOB = member("usr_bob", "Bob", "bob@example.com", ["operator"]);
const CAROL = member("usr_carol", "Carol", "carol@example.com", ["viewer"]);

function invitation(
    id: string,
    email: string,
    role: string,
    expiresAt: string,
    delivery: "delivered" | "failed" = "delivered",
    status = "pending",
): DirectoryInvitation {
    return {
        id,
        email,
        role,
        status,
        delivery,
        expires_at: expiresAt,
        created_at: "2026-01-01T00:00:00Z",
    };
}

type Page<T> = { items: T[]; next_cursor: string | null };

function pages<T>(...groups: T[][]): Page<T>[] {
    return groups.map((items, index) => ({
        items,
        next_cursor: index < groups.length - 1 ? String(index + 1) : null,
    }));
}

function group(
    departmentId: string,
    actorIds: string[],
): DepartmentMembership {
    return { department_id: departmentId, actor_ids: actorIds };
}

type World = {
    snapshot: DirectorySnapshot;
    memberPages: Page<DepartmentMembership>[];
    departments: DirectoryDepartment[];
    integrations: Integration[];
    directoryFailure?: boolean;
    membersFailure?: boolean;
    departmentsFailure?: boolean;
    integrationsFailure?: boolean;
};

function memberIntegration(
    id: string,
    ownerActorId: string,
    state = "connected",
    phone = "5521973900086",
): Integration {
    return {
        id,
        agent_id: null,
        owner_kind: "member",
        owner_actor_id: ownerActorId,
        kind: "whatsapp",
        status: "active",
        connection_state: state,
        version: 1,
        has_secret: true,
        configuration: { phone },
    };
}

function idleEventStream(): ReadableStream<Uint8Array> {
    return new ReadableStream<Uint8Array>({
        start() {},
    });
}

function baseWorld(overrides: Partial<World> = {}): World {
    return {
        snapshot: {
            organization_id: ORG,
            members: [OWNER, BOB, CAROL],
            invitations: [],
        },
        memberPages: pages(
            [group("dep_alpha", ["user:usr_owner", "user:usr_bob"])],
            [group("dep_beta", ["user:usr_bob"])],
        ),
        departments: [
            { id: "dep_alpha", name: "Alpha" },
            { id: "dep_beta", name: "Beta" },
        ],
        integrations: [],
        ...overrides,
    };
}

function serve(world: World): FakeServer {
    const server = new FakeServer();
    server.respond("GET", "/v1/directory/members", () =>
        world.directoryFailure === true
            ? apiError(503, "unavailable", "identity unavailable")
            : { status: 200, body: world.snapshot },
    );
    server.respond("GET", `/admin/v1/orgs/${ORG}/departments`, () =>
        world.departmentsFailure === true
            ? apiError(500, "internal_error", "departments down")
            : {
                  status: 200,
                  body: { items: world.departments, next_cursor: null },
              },
    );
    server.respond("GET", `/admin/v1/orgs/${ORG}/members`, (call) => {
        if (world.membersFailure === true) {
            return apiError(500, "internal_error", "members down");
        }
        const url = new URL(call.url, "http://localhost");
        const cursor = url.searchParams.get("cursor");
        const index = cursor === null ? 0 : Number(cursor);
        const page = world.memberPages[index] ?? {
            items: [],
            next_cursor: null,
        };
        return { status: 200, body: page };
    });
    server.respond("GET", "/events", () => ({
        status: 200,
        stream: idleEventStream(),
    }));
    server.respond("GET", `/admin/v1/orgs/${ORG}/integrations`, (call) => {
        if (world.integrationsFailure === true) {
            return apiError(500, "internal_error", "integrations down");
        }
        const url = new URL(call.url, "http://localhost");
        if (url.pathname !== `/admin/v1/orgs/${ORG}/integrations`) {
            return apiError(404, "not_found", "not found");
        }
        const owner = url.searchParams.get("owner_actor_id");
        const items = world.integrations.filter(
            (item) => owner === null || item.owner_actor_id === owner,
        );
        return { status: 200, body: { items, next_cursor: null } };
    });
    return server.install();
}

function LocationProbe() {
    const location = useLocation();
    return (
        <div data-testid="where">{`${location.pathname}${location.search}`}</div>
    );
}

function mount() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/usuarios`]}>
            <LocationProbe />
            <Routes>
                <Route path="/orgs/:orgId/usuarios" element={<UsersTab />} />
                <Route
                    path="/orgs/:orgId/channels/whatsapp/connect"
                    element={<div data-testid="wizard" />}
                />
            </Routes>
        </MemoryRouter>,
    );
}

async function waitForPeople(): Promise<void> {
    await screen.findByText("alice@example.com");
}

function rowFor(email: string): HTMLElement {
    const cell = screen.getByText(email);
    const row = cell.closest("tr");
    if (row === null) throw new Error(`no row for ${email}`);
    return row;
}

function stubMobileViewport(): void {
    vi.stubGlobal(
        "matchMedia",
        vi.fn((query: string) => ({
            matches: true,
            media: query,
            onchange: null,
            addEventListener: vi.fn(),
            removeEventListener: vi.fn(),
            addListener: vi.fn(),
            removeListener: vi.fn(),
            dispatchEvent: vi.fn(),
        })),
    );
}

async function openActionsMenu(
    name: string,
): Promise<{ menu: HTMLElement; user: ReturnType<typeof userEvent.setup> }> {
    const user = userEvent.setup();
    await user.click(screen.getByRole("button", { name: `Actions for ${name}` }));
    const menu = await screen.findByRole("menu", { name: `Actions for ${name}` });
    return { menu, user };
}

beforeEach(() => {
    setSession(["owner"]);
});

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
});

describe("UsersTab people and invitations", () => {
    it("bridges the Console organization to the identity tenant of the session", async () => {
        serve(baseWorld());
        sessionState.value = {
            session: {
                token: "pop_token",
                scope: "org",
                orgs: [{ id: ORG, external_tenant_id: "org_external" }],
                kind: "human",
                role: "owner",
                level: "admin",
                user: {
                    id: "usr_owner",
                    email: "alice@example.com",
                    display_name: "Alice",
                    organizations: [
                        { org_id: "org_external", name: "Alpha", roles: ["owner"] },
                    ],
                },
            },
        } as unknown as typeof sessionState.value;

        mount();
        await waitForPeople();

        expect(
            screen.queryByText("You do not have access to the people of this company"),
        ).toBeNull();
        expect(screen.getByText("alice@example.com")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Invite person" })).toBeInTheDocument();
    });

    it("lists every member with canonical roles and all departments from every page", async () => {
        const world = baseWorld({
            snapshot: {
                organization_id: ORG,
                members: [OWNER, BOB, CAROL],
                invitations: [
                    invitation(
                        "inv_dave",
                        "dave@example.com",
                        "manager",
                        new Date(Date.now() + 2 * DAY).toISOString(),
                    ),
                    invitation(
                        "inv_eva",
                        "eva@example.com",
                        "viewer",
                        new Date(Date.now() + 3 * DAY).toISOString(),
                        "failed",
                    ),
                ],
            },
        });
        const server = serve(world);

        mount();
        await waitForPeople();

        expect(within(rowFor("bob@example.com")).getByText("Operator")).toBeInTheDocument();
        expect(within(rowFor("bob@example.com")).queryByText("OPERATOR")).toBeNull();
        expect(within(rowFor("bob@example.com")).getByText("Alpha")).toBeInTheDocument();
        expect(within(rowFor("bob@example.com")).getByText("Beta")).toBeInTheDocument();
        expect(within(rowFor("carol@example.com")).getByText("No department")).toBeInTheDocument();
        expect(
            server.callsFor("GET", `/admin/v1/orgs/${ORG}/members`),
        ).toHaveLength(2);

        const dave = screen.getByText("dave@example.com").closest("tr");
        expect(dave).not.toBeNull();
        expect(within(dave as HTMLElement).getByText("Delivered")).toBeInTheDocument();
        expect(dave as HTMLElement).toHaveTextContent("Expires in 2 days");

        const eva = screen.getByText("eva@example.com").closest("tr");
        expect(eva).not.toBeNull();
        expect(within(eva as HTMLElement).getByText("Delivery failed")).toBeInTheDocument();
        expect(screen.getByText("2 pending invitations")).toBeInTheDocument();
    });

    it("keeps the people list and flags a partial failure when the department directory is unavailable", async () => {
        const world = baseWorld({
            membersFailure: true,
            departmentsFailure: true,
        });
        serve(world);

        mount();
        await waitForPeople();

        expect(
            screen.getByText("Departments could not be loaded"),
        ).toBeInTheDocument();
        expect(within(rowFor("bob@example.com")).getByText("Departments unavailable")).toBeInTheDocument();
        expect(screen.queryByText("No department")).toBeNull();
        expect(screen.getByText("3 people")).toBeInTheDocument();
    });

    it("shows the loading state before the answer and the empty state for a company with one person", async () => {
        const world = baseWorld({
            snapshot: { organization_id: ORG, members: [], invitations: [] },
            memberPages: pages([]),
            departments: [],
        });
        serve(world);

        mount();
        expect(screen.getByRole("region", { name: "Loading people" })).toBeInTheDocument();
        expect(await screen.findByText("No one else in this company")).toBeInTheDocument();
    });

    it("denies the directory to a Viewer who opens the link directly", async () => {
        setSession(["viewer"]);
        const world = baseWorld();
        const server = serve(world);

        mount();

        expect(
            screen.getByText("You do not have access to the people of this company"),
        ).toBeInTheDocument();
        expect(server.callsFor("GET", "/v1/directory/members")).toHaveLength(0);
    });
});

describe("UsersTab invitations", () => {
    it("offers only the roles an Admin can grant and every role to an Owner", async () => {
        setSession(["admin"]);
        const world = baseWorld();
        serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(screen.getByRole("button", { name: "Invite person" }));

        const adminSelect = await screen.findByLabelText("Role");
        expect(
            within(adminSelect).getAllByRole("option").map((option) => option.textContent),
        ).toEqual(["Viewer", "Operator", "Manager"]);

        cleanup();
        setSession(["owner"]);
        mount();
        await waitForPeople();
        await user.click(screen.getByRole("button", { name: "Invite person" }));

        const ownerSelect = await screen.findByLabelText("Role");
        expect(
            within(ownerSelect).getAllByRole("option").map((option) => option.textContent),
        ).toEqual(["Viewer", "Operator", "Manager", "Admin", "Owner"]);
    });

    it("blocks an e-mail that already belongs to a member and one with a pending invitation", async () => {
        const world = baseWorld({
            snapshot: {
                organization_id: ORG,
                members: [OWNER, BOB],
                invitations: [
                    invitation(
                        "inv_carol",
                        "carol@example.com",
                        "viewer",
                        new Date(Date.now() + DAY).toISOString(),
                    ),
                ],
            },
        });
        const server = serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(screen.getByRole("button", { name: "Invite person" }));
        const email = await screen.findByLabelText(/E-mail/);
        await user.type(email, "bob@example.com");
        await user.click(screen.getByRole("button", { name: "Send invitation" }));

        expect(
            screen.getByText("This e-mail already belongs to someone in the company."),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/directory/invitations")).toHaveLength(0);

        await user.clear(email);
        await user.type(email, "carol@example.com");
        await user.click(screen.getByRole("button", { name: "Send invitation" }));

        expect(
            screen.getByText(
                "This e-mail already has a pending invitation. Resend it from the list.",
            ),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/directory/invitations")).toHaveLength(0);
    });

    it("sends an invitation, selects the granted role and refreshes the list", async () => {
        const world = baseWorld();
        const server = serve(world);
        const created = invitation(
            "inv_new",
            "new@example.com",
            "manager",
            new Date(Date.now() + 3 * DAY).toISOString(),
        );
        server.respond("POST", "/v1/directory/invitations", (call) => {
            world.snapshot = {
                ...world.snapshot,
                invitations: [created],
            };
            return { status: 201, body: { invitation: created, body: call.body } };
        });
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(screen.getByRole("button", { name: "Invite person" }));
        await user.type(await screen.findByLabelText(/E-mail/), "new@example.com");
        await user.selectOptions(screen.getByLabelText("Role"), "manager");
        await user.click(screen.getByRole("button", { name: "Send invitation" }));

        await waitFor(() =>
            expect(screen.getByText("Invitation sent to new@example.com.")).toBeInTheDocument(),
        );
        const call = server.callsFor("POST", "/v1/directory/invitations")[0];
        expect(call?.body).toEqual({ email: "new@example.com", role: "manager" });
        expect(await screen.findByText("new@example.com")).toBeInTheDocument();
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("keeps the invitation and reports a delivery failure without claiming success", async () => {
        const world = baseWorld();
        const server = serve(world);
        const failed = invitation(
            "inv_failed",
            "new@example.com",
            "viewer",
            new Date(Date.now() + 3 * DAY).toISOString(),
            "failed",
        );
        server.respond("POST", "/v1/directory/invitations", () => {
            world.snapshot = { ...world.snapshot, invitations: [failed] };
            return apiError(502, "mail_failed", "smtp unavailable");
        });
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(screen.getByRole("button", { name: "Invite person" }));
        await user.type(await screen.findByLabelText(/E-mail/), "new@example.com");
        await user.click(screen.getByRole("button", { name: "Send invitation" }));

        expect(
            await screen.findByText(
                "The invitation was created, but the e-mail could not be delivered. Resend it from the list.",
            ),
        ).toBeInTheDocument();
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(screen.queryByText(/Invitation sent/)).toBeNull();
        expect(await screen.findByText("new@example.com")).toBeInTheDocument();
        expect(server.callsFor("POST", "/v1/directory/invitations")).toHaveLength(1);
    });

    it("shows an expired invitation and offers a new one", async () => {
        const world = baseWorld({
            snapshot: {
                organization_id: ORG,
                members: [OWNER],
                invitations: [
                    invitation(
                        "inv_old",
                        "old@example.com",
                        "manager",
                        new Date(Date.now() - DAY).toISOString(),
                        "failed",
                        "expired",
                    ),
                ],
            },
        });
        serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();

        const expired = screen.getByText("old@example.com").closest("tr");
        expect(expired).not.toBeNull();
        expect(within(expired as HTMLElement).getByText("Expired")).toBeInTheDocument();
        await user.click(
            within(expired as HTMLElement).getByRole("button", {
                name: "Send new invitation",
            }),
        );

        const email = await screen.findByLabelText(/E-mail/);
        expect(email).toHaveValue("old@example.com");
        expect(screen.getByLabelText("Role")).toHaveValue("manager");
    });
});

describe("UsersTab role editor", () => {
    it("disables self editing and the last Owner with the reason written next to it", async () => {
        const world = baseWorld({
            snapshot: {
                organization_id: ORG,
                members: [OWNER, BOB],
                invitations: [],
            },
        });
        serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const ownerRow = rowFor("alice@example.com");
        await user.click(within(ownerRow).getByRole("button", { name: "Edit" }));

        const drawer = await screen.findByRole("dialog");
        for (const role of ["Viewer", "Operator", "Manager", "Admin", "Owner"]) {
            expect(
                within(drawer).getByRole("checkbox", { name: new RegExp(role) }),
            ).toBeDisabled();
        }
        expect(
            within(drawer).getAllByText("You cannot change your own roles."),
        ).not.toHaveLength(0);
        expect(
            within(drawer).getByText("The company needs at least one owner."),
        ).toBeInTheDocument();
        expect(
            within(drawer).getByRole("button", { name: "Remove" }),
        ).toBeDisabled();
        expect(
            within(drawer).getByRole("button", { name: "Save changes" }),
        ).toBeDisabled();
    });

    it("does not offer a role above the caller authority", async () => {
        setSession(["admin"]);
        const world = baseWorld();
        serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(
            within(rowFor("bob@example.com")).getByRole("button", {
                name: "Edit",
            }),
        );

        const drawer = await screen.findByRole("dialog");
        expect(
            within(drawer).getByRole("checkbox", { name: /Admin/ }),
        ).toBeDisabled();
        expect(
            within(drawer).getByRole("checkbox", { name: /Owner/ }),
        ).toBeDisabled();
        expect(
            within(drawer).getByRole("checkbox", { name: /Manager/ }),
        ).toBeEnabled();
        expect(
            within(drawer).getByText("Admin is above your authority."),
        ).toBeInTheDocument();
    });

    it("reloads the member on a stale version and saves again with the fresh version", async () => {
        const world = baseWorld();
        const server = serve(world);
        let puts = 0;
        server.respond("PUT", "/v1/directory/members/usr_bob/roles", () => {
            puts += 1;
            if (puts === 1) {
                world.snapshot = {
                    ...world.snapshot,
                    members: world.snapshot.members.map((entry) =>
                        entry.id === "usr_bob"
                            ? { ...entry, roles: ["manager"], version: "v2" }
                            : entry,
                    ),
                };
                return apiError(
                    409,
                    "stale_version",
                    "the member changed since it was read",
                );
            }
            const updated = member(
                "usr_bob",
                "Bob",
                "bob@example.com",
                ["manager"],
                "v3",
            );
            world.snapshot = {
                ...world.snapshot,
                members: world.snapshot.members.map((entry) =>
                    entry.id === "usr_bob" ? updated : entry,
                ),
            };
            return { status: 200, body: { member: updated } };
        });
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(
            within(rowFor("bob@example.com")).getByRole("button", {
                name: "Edit",
            }),
        );

        const drawer = await screen.findByRole("dialog");
        await user.click(
            within(drawer).getByRole("checkbox", { name: /Manager/ }),
        );
        await user.click(
            within(drawer).getByRole("button", { name: "Save changes" }),
        );

        expect(
            await within(drawer).findByText(
                "This person changed since the editor opened. The data was reloaded; review and try again.",
            ),
        ).toBeInTheDocument();
        expect(
            within(drawer).getByRole("checkbox", { name: /Manager/ }),
        ).toBeChecked();

        await user.click(
            within(screen.getByRole("dialog")).getByRole("button", {
                name: "Save changes",
            }),
        );

        await waitFor(() => {
            expect(
                screen.getByText("Changes saved for Bob."),
            ).toBeInTheDocument();
        });
        expect(puts).toBe(2);
        const second = server.callsFor("PUT", "/v1/directory/members/usr_bob/roles")[1];
        expect(second?.body).toEqual({ roles: ["manager"], version: "v2" });
    });
});

describe("UsersTab removal and cleanup", () => {
    it("requires the typed name, then reports pending cleanup and only completes on complete", async () => {
        const world = baseWorld();
        const server = serve(world);
        server.respond("DELETE", "/v1/directory/members/usr_bob", {
            status: 202,
            body: { cleanup_id: "cl_1", status: "pending" },
        });
        let checks = 0;
        server.respond("GET", "/v1/directory/cleanup/cl_1", () => {
            checks += 1;
            return {
                status: 200,
                body: { status: checks === 1 ? "pending" : "complete" },
            };
        });
        mount();
        await waitForPeople();
        const { menu, user } = await openActionsMenu("Bob");
        await user.click(within(menu).getByRole("menuitem", { name: "Remove" }));

        const dialog = await screen.findByRole("dialog");
        const confirm = within(dialog).getByRole("button", {
            name: "Remove from company",
        });
        expect(confirm).toBeDisabled();
        await user.type(within(dialog).getByLabelText("Type Bob to confirm"), "Bob");
        expect(confirm).toBeEnabled();
        await user.click(confirm);

        await waitFor(() => {
            expect(screen.queryByText("bob@example.com")).toBeNull();
        });
        expect(
            screen.getByText("Bob was removed. The Harness cleanup is running."),
        ).toBeInTheDocument();
        expect(screen.getByText("Cleanups in progress")).toBeInTheDocument();
        expect(screen.getByText("Pending")).toBeInTheDocument();
        expect(server.callsFor("DELETE", "/v1/directory/members/usr_bob")).toHaveLength(1);

        await user.click(screen.getByRole("button", { name: "Refresh status" }));
        await waitFor(() => {
            expect(screen.getByText("Pending")).toBeInTheDocument();
        });

        await user.click(screen.getByRole("button", { name: "Refresh status" }));
        await waitFor(() => {
            expect(screen.getByText("Complete")).toBeInTheDocument();
        });
        expect(checks).toBeGreaterThanOrEqual(2);
    });

    it("offers a retry when the removal fails", async () => {
        const world = baseWorld();
        const server = serve(world);
        let attempts = 0;
        server.respond("DELETE", "/v1/directory/members/usr_bob", () => {
            attempts += 1;
            if (attempts === 1) {
                return apiError(500, "internal_error", "boom");
            }
            return {
                status: 202,
                body: { cleanup_id: "cl_2", status: "pending" },
            };
        });
        server.respond("GET", "/v1/directory/cleanup/cl_2", {
            status: 200,
            body: { status: "pending" },
        });

        mount();
        await waitForPeople();
        const { menu, user } = await openActionsMenu("Bob");
        await user.click(within(menu).getByRole("menuitem", { name: "Remove" }));

        const dialog = await screen.findByRole("dialog");
        await user.type(within(dialog).getByLabelText("Type Bob to confirm"), "Bob");
        await user.click(
            within(dialog).getByRole("button", { name: "Remove from company" }),
        );

        expect(await screen.findByText("The person could not be removed. Try again.")).toBeInTheDocument();
        expect(screen.getByText("boom")).toBeInTheDocument();
        expect(screen.getByRole("dialog")).toBeInTheDocument();

        await user.click(
            within(screen.getByRole("dialog")).getByRole("button", {
                name: "Remove from company",
            }),
        );

        await waitFor(() => {
            expect(
                screen.getByText("Bob was removed. The Harness cleanup is running."),
            ).toBeInTheDocument();
        });
        expect(attempts).toBe(2);
        expect(server.callsFor("DELETE", "/v1/directory/members/usr_bob")).toHaveLength(2);
    });
});

describe("UsersTab person editor modal", () => {
    it("opens on row click with read-only identity, roles and departments; cancel writes nothing", async () => {
        const world = baseWorld();
        const server = serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(rowFor("bob@example.com"));

        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText("Edit person")).toBeInTheDocument();
        expect(within(dialog).getByText("Identity details")).toBeInTheDocument();
        expect(within(dialog).getByText("Bob")).toBeInTheDocument();
        expect(within(dialog).getByText("bob@example.com")).toBeInTheDocument();
        expect(within(dialog).getByText("active")).toBeInTheDocument();
        expect(
            within(dialog).getByText(
                "Name, e-mail and status are managed by the identity service and cannot be changed here.",
            ),
        ).toBeInTheDocument();
        expect(
            within(dialog).getByRole("checkbox", { name: /Operator/ }),
        ).toBeChecked();
        expect(
            within(dialog).getByRole("checkbox", { name: "Alpha" }),
        ).toBeChecked();
        expect(
            within(dialog).getByRole("checkbox", { name: "Beta" }),
        ).toBeChecked();
        expect(
            within(dialog).getByRole("button", { name: "Save changes" }),
        ).toBeDisabled();

        await user.click(within(dialog).getByRole("button", { name: "Cancel" }));
        await waitFor(() => {
            expect(screen.queryByRole("dialog")).toBeNull();
        });
        expect(server.callsFor("PUT", "/v1/directory/members/usr_bob/roles")).toHaveLength(0);
        expect(
            server.callsFor(
                "PUT",
                `/admin/v1/orgs/${ORG}/departments/dep_beta/members`,
            ),
        ).toHaveLength(0);
    });

    it("saves a departments-only change through the harness endpoint without touching roles", async () => {
        const world = baseWorld();
        const server = serve(world);
        server.respond("PUT", `/admin/v1/orgs/${ORG}/departments/dep_beta/members`, {
            status: 200,
            body: {
                department_id: "dep_beta",
                actor_ids: ["user:usr_owner"],
                actors: [{ actor_id: "user:usr_owner", display_name: "Alice" }],
            },
        });
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(rowFor("bob@example.com"));
        const dialog = await screen.findByRole("dialog");
        await user.click(within(dialog).getByRole("checkbox", { name: "Beta" }));
        await user.click(
            within(dialog).getByRole("button", { name: "Save changes" }),
        );

        await waitFor(() => {
            expect(screen.getByText("Changes saved for Bob.")).toBeInTheDocument();
        });
        expect(server.callsFor("PUT", "/v1/directory/members/usr_bob/roles")).toHaveLength(0);
        const put = server.callsFor(
            "PUT",
            `/admin/v1/orgs/${ORG}/departments/dep_beta/members`,
        )[0];
        expect(put?.body).toEqual({ actor_ids: [] });
    });

    it("saves roles and departments together, roles first", async () => {
        const world = baseWorld();
        const server = serve(world);
        server.respond("PUT", "/v1/directory/members/usr_bob/roles", (call) => {
            const body = call.body as { roles: string[]; version: string };
            const updated = member(
                "usr_bob",
                "Bob",
                "bob@example.com",
                body.roles,
                "v2",
            );
            world.snapshot = {
                ...world.snapshot,
                members: world.snapshot.members.map((entry) =>
                    entry.id === "usr_bob" ? updated : entry,
                ),
            };
            return { status: 200, body: { member: updated } };
        });
        server.respond("PUT", `/admin/v1/orgs/${ORG}/departments/dep_alpha/members`, {
            status: 200,
            body: {
                department_id: "dep_alpha",
                actor_ids: ["user:usr_owner"],
                actors: [{ actor_id: "user:usr_owner", display_name: "Alice" }],
            },
        });
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(rowFor("bob@example.com"));
        const dialog = await screen.findByRole("dialog");
        await user.click(within(dialog).getByRole("checkbox", { name: /Manager/ }));
        await user.click(within(dialog).getByRole("checkbox", { name: "Alpha" }));
        await user.click(
            within(dialog).getByRole("button", { name: "Save changes" }),
        );

        await waitFor(() => {
            expect(screen.getByText("Changes saved for Bob.")).toBeInTheDocument();
        });
        const rolesPut = server.callsFor("PUT", "/v1/directory/members/usr_bob/roles")[0];
        expect(rolesPut?.body).toEqual({
            roles: ["operator", "manager"],
            version: "2026-01-01T00:00:00Z",
        });
        const deptPut = server.callsFor(
            "PUT",
            `/admin/v1/orgs/${ORG}/departments/dep_alpha/members`,
        )[0];
        expect(deptPut?.body).toEqual({ actor_ids: ["user:usr_owner"] });
        const methods = server.calls
            .filter((call) => call.method === "PUT")
            .map((call) => call.url);
        expect(methods[0]).toContain("/v1/directory/members/usr_bob/roles");
        expect(methods[1]).toContain("/departments/dep_alpha/members");
    });

    it("surfaces a department permission denial in the modal and resyncs the selection", async () => {
        const world = baseWorld();
        const server = serve(world);
        server.respond(
            "PUT",
            `/admin/v1/orgs/${ORG}/departments/dep_beta/members`,
            apiError(
                403,
                "forbidden",
                "only a manager changes the composition of a department",
            ),
        );
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(rowFor("bob@example.com"));
        const dialog = await screen.findByRole("dialog");
        await user.click(within(dialog).getByRole("checkbox", { name: "Beta" }));
        await user.click(
            within(dialog).getByRole("button", { name: "Save changes" }),
        );

        expect(
            await within(dialog).findByText(
                "only a manager changes the composition of a department",
            ),
        ).toBeInTheDocument();
        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(
            within(screen.getByRole("dialog")).getByRole("checkbox", {
                name: "Beta",
            }),
        ).toBeChecked();
        expect(server.callsFor("PUT", "/v1/directory/members/usr_bob/roles")).toHaveLength(0);
    });

    it("shows the last-owner protection when the identity service refuses the role change", async () => {
        const world = baseWorld();
        const server = serve(world);
        server.respond(
            "PUT",
            "/v1/directory/members/usr_bob/roles",
            apiError(409, "last_owner", "the company needs at least one owner"),
        );
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(rowFor("bob@example.com"));
        const dialog = await screen.findByRole("dialog");
        await user.click(within(dialog).getByRole("checkbox", { name: /Manager/ }));
        await user.click(
            within(dialog).getByRole("button", { name: "Save changes" }),
        );

        expect(
            await within(dialog).findByText(
                "The company needs at least one owner.",
            ),
        ).toBeInTheDocument();
        expect(screen.getByRole("dialog")).toBeInTheDocument();
    });

    it("falls back to the raw code for a role outside the catalogue", async () => {
        const dave = member("usr_dave", "Dave", "dave@example.com", ["auditor"]);
        const world = baseWorld({
            snapshot: {
                organization_id: ORG,
                members: [OWNER, dave],
                invitations: [],
            },
            memberPages: pages([group("dep_alpha", ["user:usr_owner"])]),
        });
        serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        expect(within(rowFor("dave@example.com")).getByText("auditor")).toBeInTheDocument();

        await user.click(rowFor("dave@example.com"));
        const dialog = await screen.findByRole("dialog");
        expect(
            within(dialog).getByRole("checkbox", { name: /Viewer/ }),
        ).toBeInTheDocument();
        expect(within(dialog).queryByText("AUDITOR")).toBeNull();
    });
});

describe("UsersTab person row actions", () => {
    it("shows the Edit button and the actions menu with edit, channels, connect and remove items", async () => {
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();

        const bobRow = rowFor("bob@example.com");
        const edit = within(bobRow).getByRole("button", { name: "Edit" });
        expect(edit).toHaveClass("sofa-button--secondary");
        expect(edit).toHaveClass("sofa-button--sm");
        const trigger = within(bobRow).getByRole("button", { name: "Actions for Bob" });
        expect(within(bobRow).queryByRole("button", { name: /Remove/ })).toBeNull();

        await user.click(trigger);
        const menu = await screen.findByRole("menu", { name: "Actions for Bob" });
        const items = within(menu).getAllByRole("menuitem");
        expect(items).toHaveLength(4);
        expect(items.map((item) => item.textContent)).toEqual([
            "Edit roles and departments",
            "Channels",
            "Connect WhatsApp",
            "Remove",
        ]);
        for (const item of items) {
            expect(item.querySelector("svg")).not.toBeNull();
        }
        expect(items[3]).toHaveClass("sofa-menu__item--danger");
        expect(items[3]).toBeEnabled();

        await user.click(items[0] as HTMLElement);
        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText("Edit person")).toBeInTheDocument();
        expect(screen.queryByRole("menu")).toBeNull();
    });

    it("opens the Channels of {name} modal from the menu and filters by the person owner", async () => {
        const world = baseWorld({
            integrations: [
                memberIntegration("int_bob", "user:usr_bob", "connected", "5521973900086"),
                memberIntegration("int_other", "user:usr_carol", "connected", "5511888888888"),
            ],
        });
        const server = serve(world);
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const { menu } = await openActionsMenu("Bob");
        await user.click(within(menu).getByRole("menuitem", { name: "Channels" }));

        const dialog = await screen.findByRole("dialog", { name: "Channels of Bob" });
        expect(await within(dialog).findByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(within(dialog).queryByText("+55 (11) 88888-8888")).toBeNull();
        expect(within(dialog).getByText("Connected")).toBeInTheDocument();
        expect(within(dialog).getByRole("button", { name: "Manage" })).toBeInTheDocument();
        expect(
            within(dialog).getByRole("button", { name: "Change device" }),
        ).toBeInTheDocument();
        expect(within(dialog).getByRole("button", { name: "Disconnect" })).toBeInTheDocument();
        expect(screen.queryByText("Edit person")).toBeNull();

        const ownerCalls = server.calls.filter((call) => {
            if (call.method !== "GET") return false;
            const url = new URL(call.url, "http://localhost");
            return (
                url.pathname === `/admin/v1/orgs/${ORG}/integrations` &&
                url.searchParams.get("owner_actor_id") === "user:usr_bob"
            );
        });
        expect(ownerCalls.length).toBeGreaterThanOrEqual(1);

        await user.click(within(dialog).getByRole("button", { name: "Close" }));
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    });

    it("navigates from Connect WhatsApp to the wizard with the person owner", async () => {
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const { menu } = await openActionsMenu("Bob");
        await user.click(within(menu).getByRole("menuitem", { name: "Connect WhatsApp" }));

        await waitFor(() => {
            expect(screen.getByTestId("wizard")).toBeInTheDocument();
        });
        const where = screen.getByTestId("where").textContent ?? "";
        const query = new URLSearchParams(where.split("?")[1] ?? "");
        expect(where.startsWith(`/orgs/${ORG}/channels/whatsapp/connect?`)).toBe(true);
        expect(query.get("owner")).toBe("user:usr_bob");
        expect(query.get("novo")).toBe("1");
        expect(query.get("from")).toBe("team");
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("shows the owner channel count chip only when the person owns member channels", async () => {
        serve(
            baseWorld({
                integrations: [
                    memberIntegration("int_b1", "user:usr_bob", "connected", "5521973900086"),
                    memberIntegration("int_b2", "user:usr_bob", "disconnected", "5511888888888"),
                    memberIntegration("int_a1", "user:usr_owner", "connected", "5511777777777"),
                    {
                        ...memberIntegration(
                            "int_agent",
                            "user:usr_carol",
                            "connected",
                            "5511666666666",
                        ),
                        agent_id: "agent_1",
                        owner_kind: "agent",
                        owner_actor_id: null,
                    },
                ],
            }),
        );

        mount();
        await waitForPeople();

        expect(await within(rowFor("bob@example.com")).findByText("2 channels")).toBeInTheDocument();
        expect(within(rowFor("bob@example.com")).getByTitle("2 channels")).toBeInTheDocument();
        expect(within(rowFor("alice@example.com")).getByText("1 channel")).toBeInTheDocument();
        expect(within(rowFor("carol@example.com")).queryByTitle(/channels?$/)).toBeNull();
    });

    it("keeps the Team screen working without chips when the integration list fails", async () => {
        serve(baseWorld({ integrationsFailure: true }));

        mount();
        await waitForPeople();

        expect(within(rowFor("bob@example.com")).getByText("Bob")).toBeInTheDocument();
        expect(within(rowFor("bob@example.com")).queryByTitle(/channels?$/)).toBeNull();
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("refreshes the owner counts when the channels modal closes", async () => {
        const world = baseWorld({
            integrations: [memberIntegration("int_bob", "user:usr_bob")],
        });
        const server = serve(world);
        const user = userEvent.setup();
        const orgListCalls = () =>
            server.calls.filter((call) => {
                if (call.method !== "GET") return false;
                const url = new URL(call.url, "http://localhost");
                return (
                    url.pathname === `/admin/v1/orgs/${ORG}/integrations` &&
                    !url.searchParams.has("owner_actor_id")
                );
            });

        mount();
        await waitForPeople();
        await waitFor(() => expect(orgListCalls()).toHaveLength(1));
        expect(
            await within(rowFor("bob@example.com")).findByText("1 channel"),
        ).toBeInTheDocument();

        const { menu } = await openActionsMenu("Bob");
        await user.click(within(menu).getByRole("menuitem", { name: "Channels" }));
        const dialog = await screen.findByRole("dialog", { name: "Channels of Bob" });
        await within(dialog).findByText("+55 (21) 97390-0086");
        await user.click(within(dialog).getByRole("button", { name: "Close" }));
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        await waitFor(() => expect(orgListCalls()).toHaveLength(2));
    });

    it("refreshes the owner counts after disconnecting a channel from the modal", async () => {
        const world = baseWorld({
            integrations: [memberIntegration("int_bob", "user:usr_bob")],
        });
        const server = serve(world);
        server.respond(
            "POST",
            `/admin/v1/orgs/${ORG}/integrations/int_bob/whatsapp/disconnect`,
            () => {
                world.integrations = [
                    memberIntegration("int_bob", "user:usr_bob", "disconnected"),
                    memberIntegration("int_bob2", "user:usr_bob", "connected", "5511888888888"),
                ];
                return {
                    status: 200,
                    body: { connection_state: "disconnected", disconnected: true },
                };
            },
        );
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const row = rowFor("bob@example.com");
        expect(await within(row).findByText("1 channel")).toBeInTheDocument();

        const { menu } = await openActionsMenu("Bob");
        await user.click(within(menu).getByRole("menuitem", { name: "Channels" }));
        const dialog = await screen.findByRole("dialog", { name: "Channels of Bob" });
        await within(dialog).findByText("+55 (21) 97390-0086");
        await user.click(within(dialog).getByRole("button", { name: "Disconnect" }));

        const confirm = await screen.findByRole("dialog", {
            name: "Disconnect WhatsApp +55 (21) 97390-0086?",
        });
        await user.click(
            within(confirm).getByRole("button", { name: "Disconnect WhatsApp" }),
        );

        await waitFor(() => {
            expect(
                server.callsFor(
                    "POST",
                    `/admin/v1/orgs/${ORG}/integrations/int_bob/whatsapp/disconnect`,
                ),
            ).toHaveLength(1);
        });
        expect(await within(row).findByText("2 channels")).toBeInTheDocument();
    });

    it("disables Remove with the existing self-removal reason", async () => {
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(screen.getByRole("button", { name: "Actions for Alice" }));
        const menu = await screen.findByRole("menu", { name: "Actions for Alice" });
        expect(
            within(menu).getByRole("menuitem", { name: "Edit roles and departments" }),
        ).toBeEnabled();
        const remove = within(menu).getByRole("menuitem", { name: /Remove/ });
        expect(remove).toBeDisabled();
        expect(remove).toHaveTextContent("You cannot change your own roles.");
    });

    it("disables Remove with the existing authority reason", async () => {
        setSession(["admin"]);
        const dana = member("usr_dana", "Dana", "dana@example.com", ["admin"]);
        serve(
            baseWorld({
                snapshot: {
                    organization_id: ORG,
                    members: [OWNER, dana],
                    invitations: [],
                },
                memberPages: pages([group("dep_alpha", ["user:usr_owner"])]),
            }),
        );
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        await user.click(screen.getByRole("button", { name: "Actions for Dana" }));
        const menu = await screen.findByRole("menu", { name: "Actions for Dana" });
        const remove = within(menu).getByRole("menuitem", { name: /Remove/ });
        expect(remove).toBeDisabled();
        expect(remove).toHaveTextContent("Admin is above your authority.");
    });

    it("translates the trigger and menu labels in pt-BR", async () => {
        forceLocale("pt-BR");
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const actionsLabel = ptBR.personActions.replace("{name}", "Bob");
        await user.click(screen.getByRole("button", { name: actionsLabel }));
        const menu = await screen.findByRole("menu", { name: actionsLabel });
        expect(
            within(menu).getByRole("menuitem", {
                name: ptBR.editRolesDepartments,
            }),
        ).toBeInTheDocument();
        expect(
            within(menu).getByRole("menuitem", { name: ptBR.remove }),
        ).toBeEnabled();
    });

    it("opens the editor from the menu edit item without opening the removal flow", async () => {
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const { menu } = await openActionsMenu("Bob");
        await user.click(
            within(menu).getByRole("menuitem", { name: "Edit roles and departments" }),
        );
        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText("Edit person")).toBeInTheDocument();
        expect(within(dialog).getByText("Bob")).toBeInTheDocument();
        expect(screen.queryByText("Remove Bob from the company")).toBeNull();
    });
});

describe("UsersTab mobile person cards", () => {
    it("shows the owner channel count chip on the mobile card", async () => {
        stubMobileViewport();
        serve(
            baseWorld({
                integrations: [
                    memberIntegration("int_b1", "user:usr_bob", "connected", "5521973900086"),
                    memberIntegration("int_b2", "user:usr_bob", "disconnected", "5511888888888"),
                ],
            }),
        );

        mount();
        await waitForPeople();
        const card = screen
            .getByText("bob@example.com")
            .closest("article") as HTMLElement;
        expect(await within(card).findByText("2 channels")).toBeInTheDocument();
        expect(within(card).getByTitle("2 channels")).toBeInTheDocument();
    });
    it("keeps the card click opening the editor while the menu trigger and items do not", async () => {
        stubMobileViewport();
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const card = screen.getByText("bob@example.com").closest("article");
        expect(card).not.toBeNull();
        const article = card as HTMLElement;
        expect(article).toHaveClass("poph-co-access-card--clickable");

        await user.click(article);
        const editor = await screen.findByRole("dialog");
        expect(within(editor).getByText("Edit person")).toBeInTheDocument();
        await user.click(within(editor).getByRole("button", { name: "Cancel" }));
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

        await user.click(
            within(article).getByRole("button", { name: "Actions for Bob" }),
        );
        const menu = await screen.findByRole("menu", { name: "Actions for Bob" });
        expect(screen.queryByRole("dialog")).toBeNull();

        await user.click(
            within(menu).getByRole("menuitem", {
                name: "Edit roles and departments",
            }),
        );
        const reopened = await screen.findByRole("dialog");
        expect(within(reopened).getByText("Edit person")).toBeInTheDocument();
        await user.click(within(reopened).getByRole("button", { name: "Cancel" }));
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());

        await user.click(
            within(article).getByRole("button", { name: "Actions for Bob" }),
        );
        const secondMenu = await screen.findByRole("menu", { name: "Actions for Bob" });
        await user.click(within(secondMenu).getByRole("menuitem", { name: "Remove" }));
        const removal = await screen.findByRole("dialog");
        expect(
            within(removal).getByText("Remove Bob from the company"),
        ).toBeInTheDocument();
        expect(screen.queryByText("Edit person")).toBeNull();
    });

    it("opens the editor from the mobile Edit button", async () => {
        stubMobileViewport();
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const article = screen
            .getByText("bob@example.com")
            .closest("article") as HTMLElement;
        await user.click(within(article).getByRole("button", { name: "Edit" }));
        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText("Edit person")).toBeInTheDocument();
    });
});

describe("UsersTab row action keyboard", () => {
    it("reaches Edit and the menu trigger by Tab, opens with Enter, and closes with Escape returning focus", async () => {
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const bobRow = rowFor("bob@example.com");
        const edit = within(bobRow).getByRole("button", { name: "Edit" });
        const trigger = within(bobRow).getByRole("button", { name: "Actions for Bob" });

        for (let step = 0; step < 12 && document.activeElement !== edit; step += 1) {
            await user.tab();
        }
        expect(edit).toHaveFocus();
        await user.tab();
        expect(trigger).toHaveFocus();

        await user.keyboard("{Enter}");
        expect(
            await screen.findByRole("menu", { name: "Actions for Bob" }),
        ).toBeInTheDocument();

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
        expect(trigger).toHaveFocus();
    });

    it("opens the menu with Space on the trigger and closes it with Escape", async () => {
        serve(baseWorld());
        const user = userEvent.setup();

        mount();
        await waitForPeople();
        const trigger = screen.getByRole("button", { name: "Actions for Bob" });
        trigger.focus();
        await user.keyboard(" ");
        expect(
            await screen.findByRole("menu", { name: "Actions for Bob" }),
        ).toBeInTheDocument();
        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("menu")).toBeNull());
        expect(trigger).toHaveFocus();
    });
});

describe("UsersTab invitation row actions", () => {
    it("keeps a single secondary small action on pending and expired invitations", async () => {
        serve(
            baseWorld({
                snapshot: {
                    organization_id: ORG,
                    members: [OWNER],
                    invitations: [
                        invitation(
                            "inv_pending",
                            "pending@example.com",
                            "viewer",
                            new Date(Date.now() + DAY).toISOString(),
                        ),
                        invitation(
                            "inv_expired",
                            "expired@example.com",
                            "viewer",
                            new Date(Date.now() - DAY).toISOString(),
                            "failed",
                            "expired",
                        ),
                    ],
                },
            }),
        );

        mount();
        await waitForPeople();

        const pendingRow = screen
            .getByText("pending@example.com")
            .closest("tr") as HTMLElement;
        const pendingButtons = within(pendingRow).getAllByRole("button");
        expect(pendingButtons).toHaveLength(1);
        expect(pendingButtons[0]).toHaveAccessibleName("Resend");
        expect(pendingButtons[0]).toHaveClass("sofa-button--secondary");
        expect(pendingButtons[0]).toHaveClass("sofa-button--sm");

        const expiredRow = screen
            .getByText("expired@example.com")
            .closest("tr") as HTMLElement;
        const expiredButtons = within(expiredRow).getAllByRole("button");
        expect(expiredButtons).toHaveLength(1);
        expect(expiredButtons[0]).toHaveAccessibleName("Send new invitation");
        expect(expiredButtons[0]).toHaveClass("sofa-button--secondary");
        expect(expiredButtons[0]).toHaveClass("sofa-button--sm");
    });
});

describe("directory strings", () => {
    it("keeps the same keys and placeholders in both locales", () => {
        const english = Object.keys(enUS).sort();
        expect(Object.keys(ptBR).sort()).toEqual(english);
        for (const key of english) {
            const en = enUS[key as keyof typeof enUS];
            const pt = ptBR[key as keyof typeof ptBR];
            expect(en.trim(), `${key} in en-US`).not.toBe("");
            expect(pt.trim(), `${key} in pt-BR`).not.toBe("");
            const placeholders = (text: string) =>
                [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1] ?? "").sort();
            expect(placeholders(pt), key).toEqual(placeholders(en));
        }
        expect(directoryUsersTabLabel("en-US")).toBe("Users");
        expect(DIRECTORY_USERS_TAB_ID).toBe("users");
    });
});

describe("CompanyHeader extension tabs", () => {
    const org = {
        id: ORG,
        name: "Alpha",
        slug: "alpha",
        status: "active",
        version: 1,
        config: {},
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
    } as Org;
    const extensionTabs = [
        {
            id: DIRECTORY_USERS_TAB_ID,
            label: "Users",
            element: null,
            adminOnly: true,
        },
    ];

    it("puts the extension tab right after Access Keys and keeps the existing order", () => {
        render(
            <CompanyHeader
                org={org}
                tab="data"
                onChangeTab={vi.fn()}
                admin
                advanced={false}
                extensionTabs={extensionTabs}
            />,
        );

        expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual([
            "Data",
            "AI Models",
            "Access Keys",
            "Users",
            "MCP",
            "Backup",
        ]);
    });

    it("hides an admin-only extension from a non-admin without moving the built-in tabs", () => {
        render(
            <CompanyHeader
                org={org}
                tab="data"
                onChangeTab={vi.fn()}
                admin={false}
                advanced={false}
                extensionTabs={extensionTabs}
            />,
        );

        expect(screen.getAllByRole("tab").map((tab) => tab.textContent)).toEqual([
            "Data",
            "AI Models",
        ]);
    });
});
