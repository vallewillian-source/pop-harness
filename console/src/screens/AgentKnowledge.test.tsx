
import { describe, expect, it } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { GuardChangesProvider } from "../components/GuardChanges";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { AgentKnowledge } from "./AgentKnowledge";

const ORG = "org_1";
const AGENT = "ag_1";

type Group = {
    id: string;
    org_id: string;
    name: string;
    description: string;
    status: string;
    version: number;
    created_at: number;
    updated_at: number;
    agents?: string[];
};

type Item = {
    id: string;
    org_id: string;
    group_id: string;
    title: string;
    content: string;
    tags: string[];
    position: number;
    status: string;
    version: number;
    created_at: number;
    updated_at: number;
};

function group(partial: Partial<Group> & { id: string; name: string }): Group {
    return {
        org_id: ORG,
        description: "",
        status: "active",
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        agents: [],
        ...partial,
    };
}

function item(partial: Partial<Item> & { id: string; title: string }): Item {
    return {
        org_id: ORG,
        group_id: "group-1",
        content: "The delivery deadline for the countryside is up to 8 business days.",
        tags: [],
        position: 0,
        status: "active",
        version: 1,
        created_at: 1_700_000_000_000,
        updated_at: 1_700_000_000_000,
        ...partial,
    };
}

const AGENT_JSON = {
    id: AGENT,
    org_id: ORG,
    name: "Beatriz",
    slug: "beatriz",
    description: "Atendente da loja",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

function build() {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/agents/${AGENT}/knowledge-base`]}>
            <GuardChangesProvider>
                <Routes>
                    <Route
                        path="/orgs/:orgId/agents/:agentId/knowledge-base"
                        element={<AgentKnowledge />}
                    />
                    <Route path="/orgs/:orgId/agents" element={<div>Agents screen</div>} />
                </Routes>
            </GuardChangesProvider>
        </MemoryRouter>,
    );
}

type Scenario = {
    groups: Group[];
    items: Record<string, Item[]>;
    errorCreateGroup?: { status: number; body: unknown } | null;
};

function serverWith(scenario: Scenario): FakeServer {
    const server = new FakeServer()
        .respond("GET", `/agents/${AGENT}`, { status: 200, body: AGENT_JSON })
        .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
            status: 200,
            body: { items: [AGENT_JSON], next_cursor: null },
        });

    server.respond("GET", "/items", (call) => {
        const groupId = call.url.split("/knowledge/")[1]?.split("/")[0] ?? "";
        return {
            status: 200,
            body: { items: scenario.items[groupId] ?? [], next_cursor: null },
        };
    });
    server.respond("POST", "/items", (call) => {
        const body = call.body as {
            title: string;
            content: string;
            tags?: string[];
            position?: number;
        };
        const groupId = call.url.split("/knowledge/")[1]?.split("/")[0] ?? "group-1";
        const created = item({
            id: "item-novo",
            group_id: groupId,
            title: body.title,
            content: body.content,
            tags: body.tags ?? [],
            position: body.position ?? 0,
        });
        scenario.items[groupId] = [...(scenario.items[groupId] ?? []), created];
        return { status: 201, body: created };
    });

    server.respond("GET", "/knowledge/group-", (call) => {
        const id = call.url.split("/knowledge/")[1]?.split("?")[0] ?? "";
        const found = scenario.groups.find((current) => current.id === id);
        return found
            ? { status: 200, body: found }
            : apiError(404, "not_found", "group not found");
    });

    server
        .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, () => ({
            status: 200,
            body: { items: scenario.groups, next_cursor: null },
        }))
        .respond("POST", `/admin/v1/orgs/${ORG}/knowledge`, (call) => {
            if (scenario.errorCreateGroup) return scenario.errorCreateGroup;
            const body = call.body as { name: string; description?: string };
            const created = group({
                id: "group-novo",
                name: body.name,
                description: body.description ?? "",
            });
            scenario.groups.push({ ...created, agents: [] });
            return { status: 201, body: created };
        })
        .respond("POST", `/agents/${AGENT}/knowledge/reindex`, {
            status: 200,
            body: {
                agent: AGENT,
                indexed: {
                    items_new: 2,
                    items_changed: 1,
                    items_unchanged: 0,
                    items_removed: 0,
                    embeddings_generated: 3,
                    passages_stored: 3,
                },
            },
        })
        .respond("DELETE", `/agents/${AGENT}/knowledge/`, { status: 200, body: {} })
        .respond("POST", `/agents/${AGENT}/knowledge/`, { status: 200, body: {} })
        .respond("DELETE", `/knowledge/group-1`, { status: 200, body: {} });

    server.respond("GET", `/admin/v1/orgs/${ORG}`, {
        status: 200,
        body: { id: ORG, name: "Example Dentistry" },
    });

    return server.install();
}

function scenarioDefault(): Scenario {
    return {
        groups: [
            group({ id: "group-1", name: "Store policies", description: "Delivery and shipping", agents: [AGENT] }),
            group({ id: "group-2", name: "Frequently asked questions", description: "General questions" }),
        ],
        items: {
            "group-1": [item({ id: "item-1", title: "Delivery deadline", tags: ["delivery"] })],
            "group-2": [],
        },
    };
}


async function chooseInMenu(
    user: ReturnType<typeof userEvent.setup>,
    row: string,
    action: string,
) {
    await user.click(screen.getByRole("button", { name: row }));
    await user.click(await screen.findByRole("menuitem", { name: action }));
}

describe("AssistantKnowledge", () => {
    it("loads the groups and the entries and marks the group used by the assistant", async () => {
        serverWith(scenarioDefault());
        build();

        expect(await screen.findByText("Store policies")).toBeInTheDocument();
        expect(screen.getByText("Frequently asked questions")).toBeInTheDocument();
        expect(await screen.findByText("Delivery deadline")).toBeInTheDocument();
        expect(screen.getByText("used by this assistant")).toBeInTheDocument();
        expect(screen.getByText("not linked")).toBeInTheDocument();
        expect(screen.getByText("Index not verified")).toBeInTheDocument();
    });

    it("shows the groups and the entries in continuous tables, with no card", async () => {
        serverWith(scenarioDefault());
        build();

        await screen.findByText("Store policies");

        const groups = screen.getByRole("table", { name: "Knowledge groups" });
        expect(within(groups).getByRole("columnheader", { name: "Group" })).toBeInTheDocument();
        expect(within(groups).getByRole("columnheader", { name: "Link" })).toBeInTheDocument();
        expect(
            within(groups).getByRole("button", { name: "Actions for Store policies" }),
        ).toBeInTheDocument();
        expect(await screen.findByRole("table", { name: "Group entries" })).toBeInTheDocument();
        expect(document.querySelector(".sofa-card")).toBeNull();
        expect(document.querySelector(".sofa-content-shell")).toBeNull();
    });

    it("changing the group in the list changes the entries shown", async () => {
        const user = userEvent.setup();
        serverWith(scenarioDefault());
        build();

        await screen.findByText("Delivery deadline");
        expect(screen.getByText("Entries · Store policies")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Frequently asked questions" }));

        expect(await screen.findByText("Group without entries")).toBeInTheDocument();
        expect(screen.getByText("Entries · Frequently asked questions")).toBeInTheDocument();
    });

    it("selects the group with the keyboard and opens the row menu with the keyboard", async () => {
        const user = userEvent.setup();
        serverWith(scenarioDefault());
        build();

        await screen.findByText("Delivery deadline");
        const name = screen.getByRole("button", { name: "Frequently asked questions" });
        name.focus();
        expect(name).toHaveFocus();
        await user.keyboard("{Enter}");
        expect(await screen.findByText("Group without entries")).toBeInTheDocument();

        const trigger = screen.getByRole("button", { name: "Actions for Store policies" });
        trigger.focus();
        await user.keyboard("{Enter}");
        const menu = await screen.findByRole("menu");
        expect(within(menu).getByRole("menuitem", { name: "Edit" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Unlink" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Delete" })).toBeInTheDocument();
    });

    it("creates the group sending the name and the body the API expects", async () => {
        const user = userEvent.setup();
        const scenario = scenarioDefault();
        const server = serverWith(scenario);
        build();

        await screen.findByText("Store policies");
        await user.click(screen.getByRole("button", { name: "New group" }));
        await waitForModalFocus();
        await user.type(screen.getByRole("textbox", { name: /^Name/ }), "Opening hours");
        await user.click(screen.getByRole("button", { name: "Create group" }));

        await waitFor(() => expect(screen.getByText("Opening hours")).toBeInTheDocument());
        const [order] = server.callsFor("POST", `/admin/v1/orgs/${ORG}/knowledge`);
        expect(order?.body).toEqual({ name: "Opening hours" });
    });

    it("creates an entry in the open group, with the character counter and the tags as a list", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Delivery deadline");
        await user.click(screen.getByRole("button", { name: "New entry" }));
        await waitForModalFocus();
        await user.type(
            screen.getByRole("textbox", { name: /^Title/ }),
            "Free shipping",
        );
        await user.type(
            screen.getByRole("textbox", { name: /^Content/ }),
            "Above R$ 199,00 shipping is free.",
        );
        await user.type(screen.getByRole("textbox", { name: /^Tags/ }), "shipping, price, shipping");
        expect(screen.getByText(/33 \/ 1000 characters/)).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Create entry" }));

        await waitFor(() => expect(screen.getByText("Free shipping")).toBeInTheDocument());
        const [order] = server.callsFor(
            "POST",
            `/admin/v1/orgs/${ORG}/knowledge/group-1/items`,
        );
        expect(order?.body).toEqual({
            title: "Free shipping",
            content: "Above R$ 199,00 shipping is free.",
            tags: ["shipping", "price"],
            position: 0,
        });
    });

    it("validates the entry before calling the API and puts the error on the field", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Delivery deadline");
        await user.click(screen.getByRole("button", { name: "New entry" }));
        await waitForModalFocus();
        await user.click(screen.getByRole("button", { name: "Create entry" }));

        expect(await screen.findByText("enter the entry title")).toBeInTheDocument();
        expect(screen.getByText("enter the entry content")).toBeInTheDocument();
        expect(server.callsFor("POST", "/items")).toHaveLength(0);
    });

    it("shows on the field the repeated name the API returns", async () => {
        const user = userEvent.setup();
        const scenario: Scenario = {
            ...scenarioDefault(),
            errorCreateGroup: {
                status: 400,
                body: {
                    code: "validation_error",
                    message: "name already exists",
                    details: { field: "name", reason: "a group with this name already exists" },
                },
            },
        };
        serverWith(scenario);
        build();

        await screen.findByText("Store policies");
        await user.click(screen.getByRole("button", { name: "New group" }));
        await waitForModalFocus();
        await user.type(screen.getByRole("textbox", { name: /^Name/ }), "Store policies");
        await user.click(screen.getByRole("button", { name: "Create group" }));

        expect(
            await screen.findByText("a group with this name already exists"),
        ).toBeInTheDocument();
        expect(screen.getByDisplayValue("Store policies")).toBeInTheDocument();
    });

    it("deletes the group only after typing the name and sends force=true", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Store policies");
        await chooseInMenu(user, "Actions for Store policies", "Delete");
        await waitForModalFocus();

        const dialog = await screen.findByRole("dialog");
        expect(await within(dialog).findByText(/The group has 1 entry/)).toBeInTheDocument();
        expect(await within(dialog).findByText(/1 assistant uses this group and will be left without it/)).toBeInTheDocument();

        const button = within(dialog).getByRole("button", { name: "Delete group" });
        expect(button).toBeDisabled();
        await user.type(
            within(dialog).getByRole("textbox", { name: /Type/ }),
            "Store policies",
        );
        await user.click(button);

        await waitFor(() =>
            expect(server.callsFor("DELETE", "/knowledge/group-1")).toHaveLength(1),
        );
        const [order] = server.callsFor("DELETE", "/knowledge/group-1");
        expect(order?.url).toContain("force=true");
    });

    it("unlinks the group from the assistant from the list row", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Store policies");
        await chooseInMenu(user, "Actions for Store policies", "Unlink");

        await waitFor(() =>
            expect(
                server.callsFor("DELETE", `/agents/${AGENT}/knowledge/group-1`),
            ).toHaveLength(1),
        );
    });

    it("on the group 412 re-reads, adopts the new version and keeps the typed name", async () => {
        const user = userEvent.setup();
        const scenario = scenarioDefault();
        scenario.groups[0]!.version = 2;
        const server = serverWith(scenario);
        server.respond("PATCH", "/knowledge/group-1", () => {
            scenario.groups[0]!.version = 3;
            return apiError(412, "version_conflict", "outdated version", {
                expected_version: 2,
                current_version: 3,
            });
        });
        build();

        await screen.findByText("Store policies");
        await chooseInMenu(user, "Actions for Store policies", "Edit");
        await waitForModalFocus();
        const field = screen.getByRole("textbox", { name: /^Name/ });
        await user.clear(field);
        await user.type(field, "New policies");
        await user.click(screen.getByRole("button", { name: "Save changes" }));

        expect(
            await screen.findByText(/Someone else saved this group before you \(now at version 3\)/),
        ).toBeInTheDocument();
        expect(screen.getByDisplayValue("New policies")).toBeInTheDocument();
        const [order] = server.callsFor("PATCH", "/knowledge/group-1");
        expect(order?.headers["if-match"]).toBe("2");
    });

    it("on the entry 412 keeps the typed text and starts using the new version", async () => {
        const user = userEvent.setup();
        const scenario = scenarioDefault();
        const server = serverWith(scenario);
        server.respond("PATCH", "/items/item-1", () => {
            scenario.items["group-1"] = [
                { ...scenario.items["group-1"]![0]!, version: 2 },
            ];
            return apiError(412, "version_conflict", "outdated version", {
                expected_version: 1,
                current_version: 2,
            });
        });
        build();

        await screen.findByText("Delivery deadline");
        await chooseInMenu(user, "Actions for Delivery deadline", "Edit");
        await waitForModalFocus();
        const content = screen.getByRole("textbox", { name: /^Content/ });
        await user.clear(content);
        await user.type(content, "The deadline changed: 10 business days.");
        await user.click(screen.getByRole("button", { name: "Save changes" }));

        expect(
            await screen.findByText(/Someone else saved this entry before you \(now at version 2\)/),
        ).toBeInTheDocument();
        expect(screen.getByDisplayValue("The deadline changed: 10 business days.")).toBeInTheDocument();
    });

    it("opens the entry editor from the entry title and returns to the list on cancel", async () => {
        const user = userEvent.setup();
        serverWith(scenarioDefault());
        const view = build();

        const title = await screen.findByRole("button", { name: "Delivery deadline" });
        expect(view.container.querySelector('[data-knowledge-kind="snippet"]')).not.toBeNull();

        await user.click(title);
        await waitForModalFocus();
        expect(screen.getByDisplayValue("Delivery deadline")).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: "Cancel" }));
        await waitFor(() =>
            expect(screen.queryByRole("dialog")).not.toBeInTheDocument(),
        );
        expect(screen.getByRole("button", { name: "Delivery deadline" })).toBeInTheDocument();
    });

    it("deletes the entry only after confirmation by title", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        server.respond("DELETE", "/items/item-1", { status: 200, body: { removed: true } });
        build();

        await screen.findByText("Delivery deadline");
        await chooseInMenu(user, "Actions for Delivery deadline", "Delete");
        await waitForModalFocus();

        const dialog = await screen.findByRole("dialog");
        const button = within(dialog).getByRole("button", { name: "Delete entry" });
        expect(button).toBeDisabled();
        await user.type(
            within(dialog).getByRole("textbox", { name: /Type/ }),
            "Delivery deadline",
        );
        await user.click(button);

        await waitFor(() =>
            expect(server.callsFor("DELETE", "/items/item-1")).toHaveLength(1),
        );
        await waitFor(() => expect(screen.queryByText("Delivery deadline")).not.toBeInTheDocument());
    });

    it("shows the empty state of a group with no entries with the create CTA", async () => {
        const scenario = scenarioDefault();
        scenario.items["group-1"] = [];
        serverWith(scenario);
        build();

        expect(await screen.findByText("Group without entries")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Create first entry" })).toBeInTheDocument();
    });

    it("shows the empty state of an organization with no groups with the create first CTA", async () => {
        const scenario = scenarioDefault();
        scenario.groups = [];
        scenario.items = {};
        serverWith(scenario);
        build();

        expect(await screen.findByText("No knowledge group")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Create first group" })).toBeInTheDocument();
    });

    it("shows the entry load error with try again", async () => {
        const user = userEvent.setup();
        const scenario = scenarioDefault();
        let fail = true;
        new FakeServer()
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: AGENT_JSON })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [AGENT_JSON], next_cursor: null },
            })
            .respond("GET", "/items", () =>
                fail
                    ? apiError(500, "internal", "falha inesperada")
                    : {
                          status: 200,
                          body: {
                              items: scenario.items["group-1"] ?? [],
                              next_cursor: null,
                          },
                      },
            )
            .respond("GET", "/knowledge/group-", {
                status: 200,
                body: scenario.groups[0],
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, {
                status: 200,
                body: { items: scenario.groups, next_cursor: null },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .install();
        build();

        expect(await screen.findByText("Could not load the entries")).toBeInTheDocument();
        fail = false;
        await user.click(screen.getByRole("button", { name: "Try again" }));
        expect(await screen.findByText("Delivery deadline")).toBeInTheDocument();
    });

    it("reindexes the assistant and shows the index report", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Index not verified");
        await user.click(screen.getByRole("button", { name: "Reindex assistant" }));

        expect(await screen.findByText("Index updated")).toBeInTheDocument();
        expect(await screen.findByText(/2 new/)).toBeInTheDocument();
        expect(screen.getByText(/3 embeddings generated/)).toBeInTheDocument();
        expect(
            server.callsFor("POST", `/agents/${AGENT}/knowledge/reindex`),
        ).toHaveLength(1);
    });

    it("explains when the embedding model is not installed", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("GET", `/agents/${AGENT}`, { status: 200, body: AGENT_JSON })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [AGENT_JSON], next_cursor: null },
            })
            .respond("GET", "/items", { status: 200, body: { items: [], next_cursor: null } })
            .respond("GET", `/knowledge/group-1`, {
                status: 200,
                body: group({ id: "group-1", name: "Store policies", agents: [AGENT] }),
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/knowledge`, {
                status: 200,
                body: {
                    items: [group({ id: "group-1", name: "Store policies", agents: [AGENT] })],
                    next_cursor: null,
                },
            })
            .respond("POST", `/agents/${AGENT}/knowledge/reindex`, () =>
                apiError(503, "embedding_unavailable", "embedding model unavailable; install the model"),
            )
            .respond("GET", `/admin/v1/orgs/${ORG}`, {
                status: 200,
                body: { id: ORG, name: "Example Dentistry" },
            })
            .install();
        build();

        await screen.findByText("Store policies");
        await user.click(screen.getByRole("button", { name: "Reindex assistant" }));

        expect(
            await screen.findByText(/The index did not change\. Install the embedding model/),
        ).toBeInTheDocument();
        expect(server.callsFor("POST", "/reindex")).toHaveLength(1);
    });
});

describe("Knowledge base labels", () => {
    it("shows the groups and the entries with the link, the status and the details", async () => {
        serverWith(scenarioDefault());
        build();

        expect(await screen.findByText("Store policies")).toBeInTheDocument();
        expect(screen.getByText("Index not verified")).toBeInTheDocument();
        expect(screen.getByText("used by this assistant")).toBeInTheDocument();
        expect(screen.getByText("not linked")).toBeInTheDocument();

        const groups = screen.getByRole("table", { name: "Knowledge groups" });
        expect(within(groups).getByRole("columnheader", { name: "Group" })).toBeInTheDocument();
        expect(within(groups).getByRole("columnheader", { name: "Link" })).toBeInTheDocument();
        expect(within(groups).getByRole("columnheader", { name: "Status" })).toBeInTheDocument();
        expect(within(groups).getByRole("columnheader", { name: "Version" })).toBeInTheDocument();
        expect(within(groups).getByRole("columnheader", { name: "Actions" })).toBeInTheDocument();
        expect(
            within(groups).getByRole("button", { name: "Actions for Store policies" }),
        ).toBeInTheDocument();
        expect(screen.getAllByText("Active").length).toBeGreaterThan(0);

        const excerpts = await screen.findByRole("table", { name: "Group entries" });
        expect(within(excerpts).getByRole("columnheader", { name: "Entry" })).toBeInTheDocument();
        expect(within(excerpts).getByRole("columnheader", { name: "Details" })).toBeInTheDocument();
        expect(screen.getByText("Entries · Store policies")).toBeInTheDocument();
        expect(screen.getByText("1 entry")).toBeInTheDocument();
        expect(screen.getByText(/characters · order 0 · v1/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New entry" })).toBeInTheDocument();
    });

    it("reindexes and shows the index report", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Index not verified");
        await user.click(screen.getByRole("button", { name: "Reindex assistant" }));

        expect(await screen.findByText("Index updated")).toBeInTheDocument();
        expect(await screen.findByText(/2 new/)).toBeInTheDocument();
        expect(screen.getByText(/3 embeddings generated/)).toBeInTheDocument();
        expect(
            server.callsFor("POST", `/agents/${AGENT}/knowledge/reindex`),
        ).toHaveLength(1);
    });

    it("validates the entry before calling the API", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Delivery deadline");
        await user.click(screen.getByRole("button", { name: "New entry" }));
        await waitForModalFocus();
        await user.click(screen.getByRole("button", { name: "Create entry" }));

        expect(await screen.findByText("enter the entry title")).toBeInTheDocument();
        expect(screen.getByText("enter the entry content")).toBeInTheDocument();
        expect(screen.getByText(/0 \/ 1000 characters/)).toBeInTheDocument();
        expect(server.callsFor("POST", "/items")).toHaveLength(0);
    });

    it("deletes the group with the consequence and the confirmation by name", async () => {
        const user = userEvent.setup();
        const server = serverWith(scenarioDefault());
        build();

        await screen.findByText("Store policies");
        await user.click(
            screen.getByRole("button", { name: "Actions for Store policies" }),
        );
        await user.click(await screen.findByRole("menuitem", { name: "Delete" }));
        await waitForModalFocus();

        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText("Delete group?")).toBeInTheDocument();
        expect(await within(dialog).findByText(/The group has 1 entry/)).toBeInTheDocument();
        expect(
            await within(dialog).findByText(/1 assistant uses this group and will be left without it: Beatriz/),
        ).toBeInTheDocument();

        const button = within(dialog).getByRole("button", { name: "Delete group" });
        expect(button).toBeDisabled();
        await user.type(within(dialog).getByRole("textbox"), "Store policies");
        await user.click(button);

        await waitFor(() =>
            expect(server.callsFor("DELETE", "/knowledge/group-1")).toHaveLength(1),
        );
        expect(server.callsFor("DELETE", "/knowledge/group-1")[0]?.url).toContain(
            "force=true",
        );
    });

    it("opens the entry form with the hints", async () => {
        const user = userEvent.setup();
        serverWith(scenarioDefault());
        build();

        await screen.findByText("Delivery deadline");
        await user.click(screen.getByRole("button", { name: "New entry" }));
        await waitForModalFocus();

        const dialog = await screen.findByRole("dialog");
        expect(within(dialog).getByText("New entry")).toBeInTheDocument();
        expect(within(dialog).getByText("Content")).toBeInTheDocument();
        expect(
            within(dialog).getByText(/This is the text the assistant receives in the query/),
        ).toBeInTheDocument();
        expect(within(dialog).getByText("Order")).toBeInTheDocument();
        expect(within(dialog).getByText(/lower appears first/)).toBeInTheDocument();
    });
});
