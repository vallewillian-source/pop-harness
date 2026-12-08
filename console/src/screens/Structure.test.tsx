
import { afterEach, beforeEach, describe, expect, it } from "vitest";
import { act, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { setLocale } from "../i18n";
import { SessionProvider } from "../session/Session";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { Structure } from "./Structure";

const ORG = "org_1";
const SESSION_KEY = "poph-console.sessao";
const ORGS = [{ id: ORG, name: "Example" }];

function invite(
    id: string,
    actorId: string,
    invitedBy = "user:manager",
    createdAt = 1_700_000_000_000,
) {
    return {
        id,
        department_id: "dep_1",
        department_name: "Finance",
        actor_id: actorId,
        invited_by: invitedBy,
        created_at: createdAt,
    };
}

function prepareTokenSession(): void {
    window.sessionStorage.setItem(
        SESSION_KEY,
        JSON.stringify({
            token: "pophg_test",
            scope: "global",
            orgs: ORGS,
            kind: "token",
            role: null,
            level: "admin",
            user: null,
        }),
    );
}

function prepareHumanSession(role: string): void {
    window.sessionStorage.setItem(
        SESSION_KEY,
        JSON.stringify({
            token: "",
            scope: "org",
            orgs: ORGS,
            kind: "human",
            role,
            user: {
                id: "user:ana",
                email: "ana@example.com",
                display_name: "Ana",
                organizations: [{ org_id: ORG, name: "Example", roles: [role] }],
            },
        }),
    );
}

function department(id: string, name: string, description = "") {
    return {
        id,
        org_id: ORG,
        name: name,
        description: description,
        status: "active",
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
    };
}

function category(id: string, name: string) {
    return { ...department(id, name), description: "" };
}

function build() {
    return render(
        <SessionProvider>
            <MemoryRouter initialEntries={[`/orgs/${ORG}/structure`]}>
                <Routes>
                    <Route path="/orgs/:orgId/structure" element={<Structure />} />
                </Routes>
            </MemoryRouter>
        </SessionProvider>,
    );
}

describe("Structure", () => {
    beforeEach(() => {
        prepareTokenSession();
    });

    it("shows departments with the assistant count and the categories on the same screen", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: {
                    items: [
                        department("dep_1", "Finance", "Billing and agreements"),
                        department("dep_2", "On call"),
                    ],
                    next_cursor: null,
                },
            })
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/agents`,
                {
                    status: 200,
                    body: {
                        items: [
                            { id: "ag_1", name: "Attendant", default_department_id: "dep_1", human_handoff_department_id: "dep_1" },
                            { id: "ag_2", name: "Triage", default_department_id: null, human_handoff_department_id: "dep_1" },
                        ],
                        next_cursor: null,
                    },
                },
            )
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [category("cat_1", "Orthodontics")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .install();

        build();

        const list = await screen.findByRole("list", { name: "List of departments" });
        expect(within(list).getByText("Finance")).toBeInTheDocument();
        expect(within(list).getByText("2 assistants")).toBeInTheDocument();
        expect(within(list).getByText("On call")).toBeInTheDocument();
        expect(within(list).getByText("0 assistants")).toBeInTheDocument();
        expect(
            within(screen.getByRole("list", { name: "List of product categories" })).getByText(
                "Orthodontics",
            ),
        ).toBeInTheDocument();
    });

    it("a category has a delete button, and the screen no longer says the deletion was left out", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [category("cat_1", "Orthodontics")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: { id: ORG, name: "Example" } })
            .install();

        build();

        const list = await screen.findByRole("list", { name: "List of product categories" });
        expect(within(list).getByRole("button", { name: "Delete category Orthodontics" })).toBeInTheDocument();
        expect(screen.queryByText(/Deleting a category is not on this screen/)).toBeNull();
    });

    it("the department empty state offers the CTA and opens the creation form", async () => {
        const user = userEvent.setup();
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: { id: ORG, name: "Example" } })
            .install();

        build();

        await user.click(await screen.findByRole("button", { name: "Create first department" }));
        await waitForModalFocus();

        expect(screen.getByRole("dialog", { name: "New department" })).toBeInTheDocument();
    });

    it("deleting a department shows who is left without it, unlocks the button only with the name and deletes without force", async () => {
        const user = userEvent.setup();
        let departments = [department("dep_1", "Finance"), department("dep_2", "On call")];
        const server = new FakeServer()
            .respond("DELETE", `/departments/dep_1`, () => {
                departments = departments.filter((item) => item.id !== "dep_1");
                return { status: 204 };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, () => ({
                status: 200,
                body: { items: departments, next_cursor: null },
            }))
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: {
                    items: [
                        { id: "ag_1", name: "Attendant", default_department_id: "dep_1", human_handoff_department_id: null },
                    ],
                    next_cursor: null,
                },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: { id: ORG, name: "Example" } })
            .install();

        build();

        await user.click(await screen.findByRole("button", { name: "Delete department Finance" }));
        const dialog = await screen.findByRole("dialog", { name: "Delete department?" });
        await waitForModalFocus();

        expect(await within(dialog).findByText(/1 assistant uses this department/)).toBeInTheDocument();
        expect(within(dialog).getByText("Attendant")).toBeInTheDocument();

        const confirmAction = within(dialog).getByRole("button", { name: "Delete department" });
        expect(confirmAction).toBeDisabled();

        await user.type(within(dialog).getByRole("textbox"), "Financ");
        expect(confirmAction).toBeDisabled();
        await user.type(within(dialog).getByRole("textbox"), "e");
        expect(confirmAction).toBeEnabled();

        await user.click(confirmAction);

        await waitFor(() =>
            expect(screen.queryByRole("dialog", { name: "Delete department?" })).toBeNull(),
        );
        const [order] = server.callsFor("DELETE", "/departments/dep_1");
        expect(order).toBeDefined();
        expect(order?.url).not.toContain("force");
        await waitFor(() =>
            expect(screen.queryByRole("button", { name: "Delete department Finance" })).toBeNull(),
        );
    });

    it("a category error does not take the department list down and retries alone", async () => {
        const user = userEvent.setup();
        let failures = 1;
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [department("dep_1", "Finance")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, () => {
                if (failures > 0) {
                    failures -= 1;
                    return apiError(500, "internal", "simulated failure");
                }
                return { status: 200, body: { items: [category("cat_1", "Implants")], next_cursor: null } };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: { id: ORG, name: "Example" } })
            .install();

        build();

        expect(await screen.findByText("Finance")).toBeInTheDocument();
        expect(await screen.findByText("Could not load product categories")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Try again" }));
        expect(await screen.findByText("Implants")).toBeInTheDocument();
        expect(screen.getByText("Finance")).toBeInTheDocument();
    });

    it("is two flat sections with a title, with no card", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, { status: 200, body: { items: [department("dep_1", "Finance")], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, { status: 200, body: { items: [category("cat_1", "Orthodontics")], next_cursor: null } })
            .respond("GET", `/admin/v1/orgs/${ORG}`, { status: 200, body: { id: ORG, name: "Example" } })
            .install();

        const { container } = build();

        await screen.findByRole("list", { name: "List of departments" });
        expect(screen.getByRole("heading", { level: 2, name: "Departments" })).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 2, name: "Product categories" })).toBeInTheDocument();
        expect(container.querySelector(".sofa-card")).toBeNull();
        expect(container.querySelectorAll("section.poph-section")).toHaveLength(2);
    });

    it("renders in en-US and updates live when locale changes", async () => {
        setLocale("en-US");
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [department("dep_1", "Finance")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [category("cat_1", "Orthodontics")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example" },
            })
            .install();

        build();

        expect(
            await screen.findByRole("heading", { level: 1, name: "Departments and categories" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("heading", { level: 2, name: "Departments" })).toBeInTheDocument();
        expect(
            screen.getByRole("heading", { level: 2, name: "Product categories" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New department" })).toBeInTheDocument();
        expect(screen.getAllByText("Active")).toHaveLength(2);

        act(() => {
            setLocale("en-US");
        });
        expect(
            await screen.findByRole("heading", { level: 1, name: "Departments and categories" }),
        ).toBeInTheDocument();
        expect(screen.getAllByText("Active")).toHaveLength(2);
    });

    it("an admin invites from the department row and the invite appears in the pending list", async () => {
        const user = userEvent.setup();
        let invites: ReturnType<typeof invite>[] = [];
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments/dep_1/invites`, () => ({
                status: 200,
                body: { invites },
            }))
            .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
                status: 200,
                body: {
                    items: [
                        { department_id: "dep_1", actor_ids: ["user:ana", "user:bruno"] },
                    ],
                    next_cursor: null,
                },
            })
            .respond("POST", `/admin/v1/orgs/${ORG}/departments/dep_1/invites`, () => {
                const created = invite("inv_1", "user:bruno");
                invites = [created];
                return { status: 201, body: created };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [department("dep_1", "Finance")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example" },
            })
            .install();

        build();

        await user.click(
            await screen.findByRole("button", {
                name: "Invite someone to department Finance",
            }),
        );
        const dialog = await screen.findByRole("dialog", { name: "Invite to Finance" });
        await waitForModalFocus();

        expect(dialog.querySelector('option[value="user:bruno"]')).not.toBeNull();

        const input = within(dialog).getByRole("combobox");
        await user.type(input, "user:bruno");
        await user.click(within(dialog).getByRole("button", { name: "Send invite" }));

        const list = await within(dialog).findByRole("list", {
            name: "Pending invites of the department",
        });
        expect(within(list).getByText("user:bruno")).toBeInTheDocument();
        expect(within(list).getByText(/Invited by user:manager on/)).toBeInTheDocument();
        expect(input).toHaveValue("");

        const [created] = server.callsFor("POST", "/departments/dep_1/invites");
        expect(created?.body).toEqual({ actor_id: "user:bruno" });
    });

    it("a 409 keeps the dialog open with the typed identifier and explains the conflict", async () => {
        const user = userEvent.setup();
        let reason = "the actor already has a pending invite";
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments/dep_1/invites`, {
                status: 200,
                body: { invites: [] },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("POST", `/admin/v1/orgs/${ORG}/departments/dep_1/invites`, () =>
                apiError(409, "conflict", reason),
            )
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [department("dep_1", "Finance")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example" },
            })
            .install();

        build();

        await user.click(
            await screen.findByRole("button", {
                name: "Invite someone to department Finance",
            }),
        );
        const dialog = await screen.findByRole("dialog", { name: "Invite to Finance" });
        await waitForModalFocus();

        const input = within(dialog).getByRole("combobox");
        await user.type(input, "user:ana");
        await user.click(within(dialog).getByRole("button", { name: "Send invite" }));

        expect(
            await within(dialog).findByText(
                "This person already has a pending invite to this department.",
            ),
        ).toBeInTheDocument();
        expect(input).toHaveValue("user:ana");

        reason = "the actor already belongs to the department";
        await user.click(within(dialog).getByRole("button", { name: "Send invite" }));

        expect(
            await within(dialog).findByText(
                "This person already belongs to this department.",
            ),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("dialog", { name: "Invite to Finance" }),
        ).toBeInTheDocument();
    });

    it("lists the pending invites and revokes one of them", async () => {
        const user = userEvent.setup();
        let invites = [
            invite("inv_1", "user:ana"),
            invite("inv_2", "user:bruno", "user:manager", 1_700_000_001_000),
        ];
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments/dep_1/invites`, () => ({
                status: 200,
                body: { invites },
            }))
            .respond("DELETE", `/admin/v1/orgs/${ORG}/departments/dep_1/invites/inv_1`, () => {
                invites = invites.filter((item) => item.id !== "inv_1");
                return { status: 204 };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [department("dep_1", "Finance")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example" },
            })
            .install();

        build();

        await user.click(
            await screen.findByRole("button", {
                name: "Invite someone to department Finance",
            }),
        );
        const dialog = await screen.findByRole("dialog", { name: "Invite to Finance" });
        await waitForModalFocus();

        const list = await within(dialog).findByRole("list", {
            name: "Pending invites of the department",
        });
        expect(within(list).getByText("user:ana")).toBeInTheDocument();
        expect(within(list).getByText("user:bruno")).toBeInTheDocument();

        await user.click(
            within(list).getByRole("button", { name: "Revoke the invite for user:ana" }),
        );

        await waitFor(() => expect(within(dialog).queryByText("user:ana")).toBeNull());
        expect(within(dialog).getByText("user:bruno")).toBeInTheDocument();
    });

    it("shows the empty state and retries after the invite list fails", async () => {
        const user = userEvent.setup();
        let failures = 1;
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/departments/dep_1/invites`, () => {
                if (failures > 0) {
                    failures -= 1;
                    return apiError(500, "internal", "simulated failure");
                }
                return { status: 200, body: { invites: [] } };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/members`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                status: 200,
                body: { items: [department("dep_1", "Finance")], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example" },
            })
            .install();

        build();

        await user.click(
            await screen.findByRole("button", {
                name: "Invite someone to department Finance",
            }),
        );
        const dialog = await screen.findByRole("dialog", { name: "Invite to Finance" });
        await waitForModalFocus();

        expect(
            await within(dialog).findByText("Could not load the invites"),
        ).toBeInTheDocument();

        await user.click(within(dialog).getByRole("button", { name: "Try again" }));

        expect(
            await within(dialog).findByText("No pending invite in this department."),
        ).toBeInTheDocument();
    });

    it("shows the invite action to a human manager and hides it from an operator", async () => {
        const routes = (role: string) =>
            new FakeServer()
                .respond("POST", "/v1/auth/refresh", {
                    status: 200,
                    body: {
                        access_token: "human_token",
                        token_type: "Bearer",
                        expires_in: 3600,
                        user: {
                            id: "user:ana",
                            email: "ana@example.com",
                            display_name: "Ana",
                            organizations: [{ org_id: ORG, name: "Example", roles: [role] }],
                        },
                    },
                })
                .respond("GET", `/admin/v1/orgs?limit=200`, {
                    status: 200,
                    body: { items: ORGS, next_cursor: null },
                })
                .respond("GET", `/admin/v1/orgs/${ORG}/departments`, {
                    status: 200,
                    body: { items: [department("dep_1", "Finance")], next_cursor: null },
                })
                .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                    status: 200,
                    body: { items: [], next_cursor: null },
                })
                .respond("GET", `/admin/v1/orgs/${ORG}/categories`, {
                    status: 200,
                    body: { items: [], next_cursor: null },
                })
                .respond("GET", `/admin/v1/orgs/${ORG}`, {
                    status: 200,
                    body: { id: ORG, name: "Example" },
                })
                .install();

        prepareHumanSession("manager");
        routes("manager");
        const first = build();
        expect(
            await screen.findByRole("button", {
                name: "Invite someone to department Finance",
            }),
        ).toBeInTheDocument();
        first.unmount();

        prepareHumanSession("operator");
        routes("operator");
        build();
        await screen.findByText("Finance");
        await waitFor(() =>
            expect(
                screen.queryByRole("button", {
                    name: "Invite someone to department Finance",
                }),
            ).toBeNull(),
        );
    });
});

afterEach(() => {
    setLocale("en-US");
    window.sessionStorage.removeItem(SESSION_KEY);
});
