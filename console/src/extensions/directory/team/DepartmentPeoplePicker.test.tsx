import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { setLocale } from "../../../i18n";
import { directoryTeam as directoryTeamEnUs } from "../../../i18n/en-US/directoryTeam";
import { directoryTeam as directoryTeamPtBr } from "../../../i18n/pt-BR/directoryTeam";
import { apiError, FakeServer } from "../../../testing/server";
import { ExtensionTeamDepartmentProvider } from "../../registry";
import { DepartmentPeoplePicker } from "./DepartmentPeoplePicker";

const auth = vi.hoisted(() => ({
    current: {
        kind: "human" as "human" | "token",
        role: "manager" as string | null,
        popAuth: true,
    },
}));

vi.mock("../../../session/Session", () => ({
    useSession: () => ({
        session: {
            token: "token",
            scope: "org",
            orgs: [],
            kind: auth.current.kind,
            role: auth.current.role,
            level: "write",
            user: null,
        },
        expired: false,
        booting: false,
        role: auth.current.role,
        level: "write",
        canWrite: true,
        canAdmin: false,
        externalLoginFailed: false,
    }),
}));

vi.mock("../../../ui/UiConfigProvider", () => ({
    useUiConfig: () => ({
        pop_auth: auth.current.popAuth,
        auth_mode: "external",
        token_param: "token",
        theme: {},
    }),
    useUiConfigReady: () => true,
}));

const ORG = "org_1";
const DEPARTMENT = { id: "dep_1", name: "Reception" };
const DIRECTORY = {
    organization_id: ORG,
    members: [
        {
            id: "ana",
            name: "Ana Souza",
            email: "ana@example.com",
            roles: ["viewer"],
            status: "active",
            version: "v1",
        },
        {
            id: "bruno",
            name: "Bruno Lima",
            email: "bruno@example.com",
            roles: ["manager", "operator"],
            status: "active",
            version: "v1",
        },
        {
            id: "carla",
            name: "Carla Member",
            email: "carla@example.com",
            roles: ["operator"],
            status: "active",
            version: "v1",
        },
        {
            id: "davi",
            name: "Davi Invited",
            email: "davi@example.com",
            roles: ["viewer"],
            status: "active",
            version: "v1",
        },
        {
            id: "eva",
            name: "Eva Inactive",
            email: "eva@example.com",
            roles: ["viewer"],
            status: "inactive",
            version: "v1",
        },
    ],
    invitations: [],
};
const MEMBERS = {
    items: [{ department_id: DEPARTMENT.id, actor_ids: ["user:carla"] }],
    next_cursor: null,
};
const INVITES = {
    invites: [
        {
            id: "inv_1",
            department_id: DEPARTMENT.id,
            department_name: DEPARTMENT.name,
            actor_id: "user:davi",
            invited_by: "user:marina",
            created_at: 1,
        },
    ],
};

const INVITE_PATH = `/admin/v1/orgs/${ORG}/departments/${DEPARTMENT.id}/invites`;

function directoryServer(options: {
    directory?: () => { status: number; body?: unknown };
    invite?: () => { status: number; body?: unknown };
} = {}) {
    const server = new FakeServer()
        .respond("GET", "/v1/directory/members", () =>
            options.directory === undefined
                ? { status: 200, body: DIRECTORY }
                : options.directory(),
        )
        .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
            status: 200,
            body: MEMBERS,
        })
        .respond("GET", INVITE_PATH, { status: 200, body: INVITES })
        .respond("POST", INVITE_PATH, () =>
            options.invite === undefined
                ? {
                      status: 201,
                      body: {
                          id: "inv_2",
                          department_id: DEPARTMENT.id,
                          department_name: DEPARTMENT.name,
                          actor_id: "user:ana",
                          invited_by: "user:marina",
                          created_at: 2,
                      },
                  }
                : options.invite(),
        );
    return server.install();
}

function tree() {
    return (
        <ExtensionTeamDepartmentProvider
            value={{ orgId: ORG, department: DEPARTMENT }}
        >
            <DepartmentPeoplePicker />
        </ExtensionTeamDepartmentProvider>
    );
}

beforeEach(() => {
    auth.current = { kind: "human", role: "manager", popAuth: true };
});

afterEach(() => {
    vi.unstubAllGlobals();
    setLocale("en-US");
});

describe("department people picker", () => {
    it("lists only the active people of the directory with name, e-mail and roles", async () => {
        const fake = directoryServer();
        render(tree());

        expect(await screen.findByText("Ana Souza")).toBeInTheDocument();
        expect(screen.getByText("ana@example.com")).toBeInTheDocument();
        expect(screen.getByText("Bruno Lima")).toBeInTheDocument();
        expect(screen.getByText("bruno@example.com")).toBeInTheDocument();
        expect(screen.getAllByText("VIEWER").length).toBeGreaterThan(0);
        expect(screen.getByText("MANAGER")).toBeInTheDocument();
        expect(screen.queryByText("Eva Inactive")).not.toBeInTheDocument();
        expect(screen.queryByText("eva@example.com")).not.toBeInTheDocument();
        expect(fake.callsFor("GET", "/v1/directory/members")).toHaveLength(1);
    });

    it("searches by name and by e-mail and explains an empty search", async () => {
        const user = userEvent.setup();
        directoryServer();
        render(tree());

        const search = await screen.findByRole("searchbox", {
            name: "Search people in the directory",
        });
        await user.type(search, "bruno");
        expect(screen.getByText("Bruno Lima")).toBeInTheDocument();
        expect(screen.queryByText("Ana Souza")).not.toBeInTheDocument();

        await user.clear(search);
        await user.type(search, "ana@example");
        expect(screen.getByText("Ana Souza")).toBeInTheDocument();
        expect(screen.queryByText("Bruno Lima")).not.toBeInTheDocument();

        await user.clear(search);
        await user.type(search, "zzz");
        expect(
            screen.getByText("No person matches this search"),
        ).toBeInTheDocument();
        const clear = screen.getAllByRole("button", { name: "Clear search" });
        expect(clear).toHaveLength(2);
        await user.click(clear[1] as HTMLElement);
        expect(screen.getByText("Bruno Lima")).toBeInTheDocument();
    });

    it("selects one person at a time and invites the selected person", async () => {
        const user = userEvent.setup();
        const fake = directoryServer();
        render(tree());

        const ana = await screen.findByRole("radio", { name: /Ana Souza/ });
        const bruno = screen.getByRole("radio", { name: /Bruno Lima/ });
        const invite = screen.getByRole("button", {
            name: "Invite to department",
        });
        expect(invite).toBeDisabled();

        await user.click(ana);
        expect(ana).toBeChecked();
        expect(invite).toBeEnabled();

        await user.click(bruno);
        expect(bruno).toBeChecked();
        expect(ana).not.toBeChecked();

        await user.click(ana);
        await user.click(invite);
        const dialog = await screen.findByRole("dialog", {
            name: "Invite Ana Souza to this department?",
        });
        await user.click(
            within(dialog).getByRole("button", { name: "Send invitation" }),
        );

        await waitFor(() =>
            expect(fake.callsFor("POST", "/departments/dep_1/invites")).toHaveLength(1),
        );
        expect(fake.callsFor("POST", "/departments/dep_1/invites")[0]?.body).toEqual({
            actor_id: "user:ana",
        });
        expect(
            await screen.findByText(
                "The invitation to Ana Souza is pending in this department.",
            ),
        ).toBeInTheDocument();
        const anaAfter = screen.getByRole("radio", { name: /Ana Souza/ });
        expect(anaAfter).toBeDisabled();
        const anaRow = anaAfter.closest("li");
        expect(anaRow).not.toBeNull();
        expect(
            within(anaRow as HTMLElement).getByText("Invitation pending"),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Invite to department" }),
        ).toBeDisabled();
    });

    it("disables the invite when the search hides the selected person", async () => {
        const user = userEvent.setup();
        directoryServer();
        render(tree());

        await user.click(await screen.findByRole("radio", { name: /Ana Souza/ }));
        const invite = screen.getByRole("button", {
            name: "Invite to department",
        });
        expect(invite).toBeEnabled();

        await user.type(
            screen.getByRole("searchbox", {
                name: "Search people in the directory",
            }),
            "bruno",
        );
        expect(
            screen.getByRole("button", { name: "Invite to department" }),
        ).toBeDisabled();
    });

    it("shows the true error and lets the invitation be tried again", async () => {
        const user = userEvent.setup();
        directoryServer({
            invite: () =>
                apiError(
                    409,
                    "invite_pending",
                    "an invitation is already pending for this actor",
                ),
        });
        render(tree());

        await user.click(await screen.findByRole("radio", { name: /Ana Souza/ }));
        await user.click(
            screen.getByRole("button", { name: "Invite to department" }),
        );
        await user.click(
            within(
                await screen.findByRole("dialog", {
                    name: "Invite Ana Souza to this department?",
                }),
            ).getByRole("button", { name: "Send invitation" }),
        );

        expect(
            await screen.findByText("an invitation is already pending for this actor"),
        ).toBeInTheDocument();
        expect(screen.getByText("Could not send the invitation")).toBeInTheDocument();
        expect(screen.getByRole("radio", { name: /Ana Souza/ })).toBeChecked();

        await user.click(screen.getByRole("button", { name: "Try again" }));
        expect(
            await screen.findByRole("dialog", {
                name: "Invite Ana Souza to this department?",
            }),
        ).toBeInTheDocument();
    });

    it("disables a person who already belongs to the department or has a pending invite", async () => {
        directoryServer();
        render(tree());

        const member = await screen.findByRole("radio", { name: /Carla Member/ });
        const invited = screen.getByRole("radio", { name: /Davi Invited/ });
        expect(member).toBeDisabled();
        expect(invited).toBeDisabled();
        expect(screen.getByText("Already in this department")).toBeInTheDocument();
        expect(screen.getByText("Invitation pending")).toBeInTheDocument();
        expect(screen.getByRole("radio", { name: /Bruno Lima/ })).toBeEnabled();
    });

    it("shows the denied state for a role that cannot invite", async () => {
        auth.current = { kind: "human", role: "viewer", popAuth: true };
        const fake = directoryServer();
        render(tree());

        expect(
            await screen.findByText("Only a manager invites people"),
        ).toBeInTheDocument();
        expect(screen.queryByRole("radio")).not.toBeInTheDocument();
        expect(fake.callsFor("GET", "/v1/directory/members")).toHaveLength(0);
    });

    it("renders nothing when the runtime configuration is off so the drawer stays as today", async () => {
        auth.current = { kind: "human", role: "manager", popAuth: false };
        const fake = directoryServer();
        const { container } = render(tree());

        await waitFor(() => expect(fake.callsFor("GET", "/v1/directory/members")).toHaveLength(0));
        expect(container).toBeEmptyDOMElement();
    });

    it("surfaces a directory denial", async () => {
        directoryServer({
            directory: () => apiError(403, "forbidden", "the directory denied the read"),
        });
        render(tree());

        expect(
            await screen.findByText("The directory denied access"),
        ).toBeInTheDocument();
        expect(screen.queryByRole("radio")).not.toBeInTheDocument();
    });

    it("shows the empty directory state", async () => {
        const fake = new FakeServer()
            .respond("GET", "/v1/directory/members", {
                status: 200,
                body: { organization_id: ORG, members: [], invitations: [] },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", INVITE_PATH, { status: 200, body: { invites: [] } })
            .install();
        render(tree());

        expect(await screen.findByText("No person to invite")).toBeInTheDocument();
        expect(fake.callsFor("GET", "/v1/directory/members")).toHaveLength(1);
    });

    it("offers a retry after a directory failure", async () => {
        const user = userEvent.setup();
        let attempts = 0;
        directoryServer({
            directory: () => {
                attempts += 1;
                if (attempts === 1) {
                    return apiError(500, "unavailable", "the directory is down");
                }
                return { status: 200, body: DIRECTORY };
            },
        });
        render(tree());

        expect(
            await screen.findByText("Could not load the directory"),
        ).toBeInTheDocument();
        expect(screen.getByText("the directory is down")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Try again" }));
        expect(await screen.findByText("Ana Souza")).toBeInTheDocument();
    });

    it("keeps both locale dictionaries in sync and renders the pt-BR copy", async () => {
        expect(Object.keys(directoryTeamPtBr).sort()).toEqual(
            Object.keys(directoryTeamEnUs).sort(),
        );
        setLocale("pt-BR");
        directoryServer();
        render(tree());

        expect(await screen.findByText("Ana Souza")).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: "Convidar para o setor" }),
        ).toBeInTheDocument();
        expect(
            screen.queryByText("Invite to department"),
        ).not.toBeInTheDocument();
    });
});
