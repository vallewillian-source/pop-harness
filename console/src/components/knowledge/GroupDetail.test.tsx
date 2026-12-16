import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { setLocale } from "../../i18n";
import type { Agent } from "../../api/agents";
import type { KnowledgeGroup, KnowledgeItem } from "../../api/knowledge";
import { EMPTY_FILTERS, type KnowledgeRow } from "./libraryData";
import { GroupDetail, type GroupDetailActions } from "./GroupDetail";

const ORG = "org-1";

const agent: Agent = {
    id: "agent-bia",
    org_id: ORG,
    name: "Bia Attendant",
    slug: "bia-attendant",
    description: "Answers questions and books appointments",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1,
    updated_at: 1,
};

const group: KnowledgeGroup = {
    id: "group-1",
    org_id: ORG,
    name: "Policies and hours",
    description: "Opening hours, cancellation and refunds.",
    status: "active",
    version: 3,
    created_at: 1_700_000_000,
    updated_at: 1_700_000_000,
    agents: [agent.id],
};

function snippet(id: string, title: string, position: number): KnowledgeItem {
    return {
        id,
        org_id: ORG,
        group_id: group.id,
        title,
        content: "Text the assistant reads before answering.",
        tags: ["agenda"],
        position,
        status: "active",
        version: 2,
        created_at: 1_700_000_000,
        updated_at: 1_700_000_000,
    };
}

function actions(): GroupDetailActions {
    return {
        editGroup: vi.fn(),
        newSnippet: vi.fn(),
        manageLinks: vi.fn(),
        editSnippet: vi.fn(),
        deleteSnippet: vi.fn(),
        reindexGroup: vi.fn(),
        copyId: vi.fn(),
        archiveGroup: vi.fn(),
        deleteGroup: vi.fn(),
    };
}

function row(items: KnowledgeItem[]): KnowledgeRow {
    return {
        group,
        items,
        agents: [agent],
        snippets: items.length,
        warning: null,
    };
}

afterEach(() => {
    setLocale("en-US");
});

describe("GroupDetail", () => {
    it("renders the group, its linked assistant and the snippets in order", () => {
        render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("item-2", "Cancellation", 1), snippet("item-1", "Opening hours", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={actions()}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        expect(screen.getByRole("heading", { name: "Policies and hours" })).toBeInTheDocument();
        expect(screen.getByText("Showing 2 of 2 snippets")).toBeInTheDocument();
        expect(screen.getByRole("link", { name: /Bia/ })).toHaveAttribute(
            "href",
            "/orgs/org-1/agents/agent-bia/knowledge-base",
        );
        const titles = screen.getAllByRole("heading", { level: 3 }).map((node) => node.textContent);
        expect(titles).toEqual(["Opening hours", "Cancellation"]);
    });

    it("sends edit and delete intents for a snippet", async () => {
        const handlers = actions();
        render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("item-1", "Opening hours", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced
                    actions={handlers}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        await userEvent.click(
            screen.getByRole("button", { name: "Edit snippet Opening hours" }),
        );
        await userEvent.click(
            screen.getByRole("button", { name: "Delete snippet Opening hours" }),
        );
        expect(handlers.editSnippet).toHaveBeenCalledWith("item-1");
        expect(handlers.deleteSnippet).toHaveBeenCalledWith("item-1");
    });

    it("opens the editor from the snippet title button, by click and by keyboard", async () => {
        const handlers = actions();
        render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("item-1", "Opening hours", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={handlers}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        const open = screen.getByRole("button", { name: "Opening hours" });
        await userEvent.click(open);
        expect(handlers.editSnippet).toHaveBeenCalledWith("item-1");

        open.focus();
        await userEvent.keyboard("{Enter}");
        expect(handlers.editSnippet).toHaveBeenCalledTimes(2);
    });

    it("shows a kind icon per snippet with the generic icon as fallback", () => {
        const { container } = render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([
                        snippet("item-1", "Price list.pdf", 0),
                        snippet("item-2", "photo.png", 1),
                        snippet("item-3", "Opening hours", 2),
                    ])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={actions()}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        expect(container.querySelector('[data-knowledge-kind="pdf"]')).not.toBeNull();
        expect(container.querySelector('[data-knowledge-kind="image"]')).not.toBeNull();
        expect(container.querySelector('[data-knowledge-kind="snippet"]')).not.toBeNull();
    });

    it("explains an empty group and offers the first snippet", async () => {
        const handlers = actions();
        render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={handlers}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );

        expect(screen.getByText("This group is empty")).toBeInTheDocument();
        await userEvent.click(screen.getByRole("button", { name: "Create first snippet" }));
        expect(handlers.newSnippet).toHaveBeenCalled();
    });

    it("keeps technical identifiers out of the essential header", () => {
        const { rerender } = render(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("01a2372b-e54e", "Opening hours", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced={false}
                    actions={actions()}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );
        expect(screen.queryByText(/01a2372b/)).not.toBeInTheDocument();

        rerender(
            <MemoryRouter>
                <GroupDetail
                    orgId={ORG}
                    row={row([snippet("01a2372b-e54e", "Opening hours", 0)])}
                    filters={EMPTY_FILTERS}
                    advanced
                    actions={actions()}
                    onSnippetFilter={() => undefined}
                    onClearSnippetFilter={() => undefined}
                />
            </MemoryRouter>,
        );
        expect(screen.getAllByText(/01a2372b/).length).toBeGreaterThan(0);
    });
});
