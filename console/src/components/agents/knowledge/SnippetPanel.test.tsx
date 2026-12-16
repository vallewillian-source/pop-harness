import { cleanup, render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { KnowledgeGroup, KnowledgeItem } from "../../../api/knowledge";
import { ConsoleModeProvider } from "../../shell/mode";
import { SnippetPanel } from "./SnippetPanel";

const GROUP: KnowledgeGroup = {
    id: "group-1",
    org_id: "org_1",
    name: "FAQ",
    description: "",
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
};

const ITEM: KnowledgeItem = {
    id: "item-1",
    org_id: "org_1",
    group_id: "group-1",
    title: "Opening hours",
    content: "Monday to Friday, 8am to 6pm.",
    tags: ["hours"],
    position: 0,
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
};

function renderPanel(onEdit = vi.fn(), onDelete = vi.fn(), item: KnowledgeItem = ITEM) {
    const view = render(
        <ConsoleModeProvider>
            <SnippetPanel
                group={GROUP}
                items={[item]}
                loading={false}
                error={null}
                filter=""
                onFilter={() => undefined}
                onRetry={() => undefined}
                onUnlink={() => undefined}
                onNew={() => undefined}
                onEdit={onEdit}
                onDelete={onDelete}
                libraryEmpty={false}
                onLink={() => undefined}
                onCreateGroup={() => undefined}
            />
        </ConsoleModeProvider>,
    );
    return { onEdit, onDelete, container: view.container };
}

describe("snippet cards", () => {
    afterEach(() => cleanup());

    it("open the editor from one button that covers the whole card", async () => {
        const { onEdit } = renderPanel();

        const open = screen.getByRole("button", { name: "Edit Opening hours" });
        expect(open).toHaveClass("poph-knw__snippet-open");
        expect(open.closest(".poph-knw__snippet")).not.toBeNull();
        expect(screen.getAllByRole("button", { name: /^Edit / })).toHaveLength(1);

        await userEvent.click(open);
        expect(onEdit).toHaveBeenCalledWith(ITEM);
    });

    it("show the kind icon of the snippet inside the opening button", () => {
        const { container } = renderPanel(
            vi.fn(),
            vi.fn(),
            { ...ITEM, title: "Price list.pdf" },
        );

        const kind = container.querySelector('[data-knowledge-kind="pdf"]');
        expect(kind).not.toBeNull();
        expect(kind?.closest(".poph-knw__snippet-open")).not.toBeNull();
    });

    it("keep delete as its own action that does not open the editor", async () => {
        const { onEdit, onDelete } = renderPanel();

        await userEvent.click(screen.getByRole("button", { name: "Delete Opening hours" }));
        expect(onDelete).toHaveBeenCalledWith(ITEM);
        expect(onEdit).not.toHaveBeenCalled();
    });
});
