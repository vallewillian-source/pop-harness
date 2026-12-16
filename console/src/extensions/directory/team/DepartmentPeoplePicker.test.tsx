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
const TEAM = {
    people: [
        { id: "usr_ana", name: "Ana Souza" },
        { id: "usr_bruno", name: "Bruno Lima" },
        { id: "usr_carla", name: "Carla Member" },
        { id: "usr_davi", name: "Davi Invited" },
    ],
};
const MEMBERS = {
    items: [{ department_id: DEPARTMENT.id, actor_ids: ["user:usr_carla"] }],
    next_cursor: null,
};
const INVITES = {
    invites: [
        {
            id: "inv_1",
            department_id: DEPARTMENT.id,
            department_name: DEPARTMENT.name,
            actor_id: "user:usr_davi",
            invited_by: "user:usr_marina",
            created_at: 1,
        },
    ],
};

const INVITE_PATH = `/admin/v1/orgs/${ORG}/departments/${DEPARTMENT.id}/invites`;

function directoryServer(options: {
    team?: () => { status: number; body?: unknown };
    invite?: () => { status: number; body?: unknown };
} = {}) {
    const server = new FakeServer()
        .respond("GET", "/v1/directory/team", () =>
            options.team === undefined
                ? { status: 200, body: TEAM }
                : options.team(),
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
                          actor_id: "user:usr_ana",
                          invited_by: "user:usr_marina",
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
    it("reads the minimal team directory and shows name and avatar only", async () => {
        const fake = directoryServer();
        render(tree());

        expect(await screen.findByText("Ana Souza")).toBeInTheDocument();
        expect(screen.getByText("Bruno Lima")).toBeInTheDocument();
        expect(screen.queryByText("Only a manager invites people")).not.toBeInTheDocument();
        expect(screen.queryByText("ana@example.com")).not.toBeInTheDocument();
        expect(screen.queryByText("VIEWER")).not.toBeInTheDocument();
        expect(screen.queryByText("MANAGER")).not.toBeInTheDocument();
        expect(screen.queryByText("OPERATOR")).not.toBeInTheDocument();
        expect(screen.getAllByRole("radio")).toHaveLength(4);
        const anaRow = screen.getByRole("radio", { name: /Ana Souza/ }).closest("li");
        expect(anaRow).not.toBeNull();
        expect(anaRow?.querySelector(".sofa-avatar")).not.toBeNull();
        expect(
            (
                anaRow?.querySelector(".sofa-avatar") as HTMLElement
            ).style.getPropertyValue("--pop-screen-identity"),
        ).toBe("var(--pop-identity-members)");
        expect(fake.callsFor("GET", "/v1/directory/team")).toHaveLength(1);
        expect(fake.callsFor("GET", "/v1/directory/members")).toHaveLength(0);
    });

    it.each(["manager", "admin", "owner"])(
        "loads the team directory for %s",
        async (role) => {
            auth.current = { kind: "human", role: role, popAuth: true };
            const fake = directoryServer();
            render(tree());

            expect(await screen.findByText("Ana Souza")).toBeInTheDocument();
            expect(
                screen.queryByText("Only a manager invites people"),
            ).not.toBeInTheDocument();
            expect(fake.callsFor("GET", "/v1/directory/team")).toHaveLength(1);
        },
    );

    it("searches by name and explains an empty search without offering e-mail search", async () => {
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
        await user.type(search, "ana");
        expect(screen.getByText("Ana Souza")).toBeInTheDocument();
        expect(screen.queryByText("Bruno Lima")).not.toBeInTheDocument();

        await user.clear(search);
        await user.type(search, "ana@example.com");
        expect(
            screen.getByText("No person matches this search"),
        ).toBeInTheDocument();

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
            actor_id: "user:usr_ana",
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

    it("selects a person with the keyboard inside the labelled group", async () => {
        const user = userEvent.setup();
        directoryServer();
        render(tree());

        const group = await screen.findByRole("group", {
            name: /People in the directory/,
        });
        expect(group).toBeInTheDocument();

        const ana = screen.getByRole("radio", { name: /Ana Souza/ });
        ana.focus();
        expect(ana).toHaveFocus();
        await user.keyboard(" ");
        expect(ana).toBeChecked();
        expect(
            screen.getByRole("button", { name: "Invite to department" }),
        ).toBeEnabled();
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

    it.each(["viewer", "operator"])(
        "shows the denied state for %s without calling the directory",
        async (role) => {
            auth.current = { kind: "human", role: role, popAuth: true };
            const fake = directoryServer();
            render(tree());

            expect(
                await screen.findByText("Only a manager invites people"),
            ).toBeInTheDocument();
            expect(screen.queryByRole("radio")).not.toBeInTheDocument();
            expect(fake.callsFor("GET", "/v1/directory/team")).toHaveLength(0);
        },
    );

    it("renders nothing when the runtime configuration is off so the drawer stays as today", async () => {
        auth.current = { kind: "human", role: "manager", popAuth: false };
        const fake = directoryServer();
        const { container } = render(tree());

        await waitFor(() =>
            expect(fake.callsFor("GET", "/v1/directory/team")).toHaveLength(0),
        );
        expect(container).toBeEmptyDOMElement();
    });

    it("surfaces a directory denial without the false denied for a manager", async () => {
        directoryServer({
            team: () => apiError(403, "forbidden", "the directory denied the read"),
        });
        render(tree());

        expect(
            await screen.findByText("The directory denied access"),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "Your account does not have permission to read the team directory.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByRole("radio")).not.toBeInTheDocument();
    });

    it("shows the empty team directory state", async () => {
        const fake = new FakeServer()
            .respond("GET", "/v1/directory/team", {
                status: 200,
                body: { people: [] },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", INVITE_PATH, { status: 200, body: { invites: [] } })
            .install();
        render(tree());

        expect(await screen.findByText("No person to invite")).toBeInTheDocument();
        expect(fake.callsFor("GET", "/v1/directory/team")).toHaveLength(1);
    });

    it("offers a retry after a directory failure", async () => {
        const user = userEvent.setup();
        let attempts = 0;
        directoryServer({
            team: () => {
                attempts += 1;
                if (attempts === 1) {
                    return apiError(500, "unavailable", "the directory is down");
                }
                return { status: 200, body: TEAM };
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
            screen.getByRole("button", { name: "Convidar para o departamento" }),
        ).toBeInTheDocument();
        expect(
            screen.queryByText("Invite to department"),
        ).not.toBeInTheDocument();
    });
});
