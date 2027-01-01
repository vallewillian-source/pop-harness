import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { InternalNewConversationModal } from "./InternalNewConversationModal";

const ACTORS = ["user:leo", "user:bia"];
const NAMES = { "user:leo": "Leo Mendes", "user:bia": "Bia Costa" };

function setup(overrides: Partial<Parameters<typeof InternalNewConversationModal>[0]> = {}) {
    const onCreate = vi.fn();
    render(
        <InternalNewConversationModal
            open
            onOpenChange={() => undefined}
            actors={ACTORS}
            names={NAMES}
            creating={false}
            error={null}
            onCreate={onCreate}
            {...overrides}
        />,
    );
    return { onCreate };
}

describe("InternalNewConversationModal", () => {
    it("starts a direct conversation with one colleague", async () => {
        const user = userEvent.setup();
        const { onCreate } = setup();

        await user.click(screen.getByRole("radio", { name: "Leo Mendes" }));
        await user.click(screen.getByRole("button", { name: "Start conversation" }));

        expect(onCreate).toHaveBeenCalledWith({
            type: "direct",
            title: null,
            participantIds: ["user:leo"],
        });
    });

    it("requires the group name and at least one colleague", async () => {
        const user = userEvent.setup();
        const { onCreate } = setup();

        await user.click(screen.getByRole("button", { name: "Group" }));
        expect(screen.queryByText("Give the group a name.")).toBeNull();
        await user.click(screen.getByRole("button", { name: "Start conversation" }));
        expect(screen.getByText("Give the group a name.")).toBeInTheDocument();
        expect(screen.getByText("Select at least one colleague.")).toBeInTheDocument();
        expect(onCreate).not.toHaveBeenCalled();

        await user.type(screen.getByLabelText(/Group name/), "Reception shift");
        await user.click(screen.getByRole("checkbox", { name: "Bia Costa" }));
        await user.click(screen.getByRole("button", { name: "Start conversation" }));

        expect(onCreate).toHaveBeenCalledWith({
            type: "group",
            title: "Reception shift",
            participantIds: ["user:bia"],
        });
    });

    it("starts in group mode when asked", () => {
        setup({ initialType: "group" });

        expect(screen.getByLabelText(/Group name/)).toBeInTheDocument();
        expect(screen.getByRole("checkbox", { name: "Leo Mendes" })).toBeInTheDocument();
        expect(screen.queryByRole("radio", { name: "Leo Mendes" })).toBeNull();
    });

    it("filters the colleagues by the search field", async () => {
        setup();

        fireEvent.change(screen.getByRole("searchbox"), { target: { value: "Bia" } });
        await waitFor(() => {
            expect(screen.queryByRole("radio", { name: "Leo Mendes" })).toBeNull();
        });
        expect(screen.getByRole("radio", { name: "Bia Costa" })).toBeInTheDocument();
    });

    it("shows the creation failure", () => {
        setup({ error: "Could not start the conversation." });
        expect(screen.getByText("Could not start the conversation.")).toBeInTheDocument();
    });
});
