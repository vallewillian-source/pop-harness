import { describe, expect, it, vi } from "vitest";
import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { InternalConversation } from "../../api/internalChat";
import { InternalParticipantsDrawer } from "./InternalParticipantsDrawer";

const GROUP: InternalConversation = {
    id: "conv_g",
    org_id: "org_1",
    channel: "internal",
    title: "Reception shift",
    type: "group",
    created_by: "user:me",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: 1 },
        { actor_id: "user:leo", role: "member", added_at: 2 },
        { actor_id: "user:bia", role: "member", added_at: 3 },
    ],
    created_at: 1,
    updated_at: 2,
    last_message_at: null,
};

const DIRECT: InternalConversation = {
    ...GROUP,
    id: "conv_d",
    title: null,
    type: "direct",
    participants: [
        { actor_id: "user:me", role: "creator", added_at: 1 },
        { actor_id: "user:leo", role: "member", added_at: 2 },
    ],
};

const NAMES = {
    "user:me": "Marina Souza",
    "user:leo": "Leo Mendes",
    "user:bia": "Bia Costa",
};

function setup(overrides: Partial<Parameters<typeof InternalParticipantsDrawer>[0]> = {}) {
    const onAdd = vi.fn();
    const onRemove = vi.fn();
    const onLeave = vi.fn();
    render(
        <InternalParticipantsDrawer
            open
            onOpenChange={() => undefined}
            conversation={GROUP}
            names={NAMES}
            memberDepartments={{ "user:me": "dep_1", "user:leo": "dep_1" }}
            departmentNames={{ dep_1: "Reception" }}
            selfId="user:me"
            canWrite
            canRemove
            candidates={["user:carlos"]}
            busy={false}
            error={null}
            onAdd={onAdd}
            onRemove={onRemove}
            onLeave={onLeave}
            {...overrides}
        />,
    );
    return { onAdd, onRemove, onLeave };
}

describe("InternalParticipantsDrawer", () => {
    it("lists the participants with the creator and you tags", () => {
        setup();
        expect(screen.getByRole("heading", { name: "Participants" })).toBeInTheDocument();
        expect(screen.getByText("Marina Souza")).toBeInTheDocument();
        expect(screen.getByText("YOU")).toBeInTheDocument();
        expect(screen.getByText("CREATOR · Reception")).toBeInTheDocument();
        expect(screen.getByText("Leo Mendes")).toBeInTheDocument();
        expect(screen.getByText("Bia Costa")).toBeInTheDocument();
    });

    it("removes another participant after the confirmation", async () => {
        const user = userEvent.setup();
        const { onRemove } = setup();
        const row = screen.getByText("Leo Mendes").closest("li");
        expect(row).not.toBeNull();
        await user.click(within(row as HTMLElement).getByRole("button", { name: "Remove" }));

        expect(screen.getByText("Remove Leo Mendes from the group?")).toBeInTheDocument();
        await user.click(
            within(screen.getByRole("dialog")).getByRole("button", { name: "Remove" }),
        );

        expect(onRemove).toHaveBeenCalledWith("user:leo");
    });

    it("does not offer removal to a member who neither created the group nor manages", () => {
        setup({ canRemove: false });
        expect(screen.queryByRole("button", { name: "Remove" })).toBeNull();
        expect(screen.getByRole("button", { name: "Leave group" })).toBeInTheDocument();
    });

    it("lets any participant leave the group after the confirmation", async () => {
        const user = userEvent.setup();
        const { onLeave } = setup({ canRemove: false });
        await user.click(screen.getByRole("button", { name: "Leave group" }));

        expect(screen.getByText("Leave Reception shift?")).toBeInTheDocument();
        await user.click(
            within(screen.getByRole("dialog")).getByRole("button", { name: "Leave group" }),
        );

        expect(onLeave).toHaveBeenCalledTimes(1);
    });

    it("offers no removal nor leaving in a direct conversation", () => {
        setup({ conversation: DIRECT });
        expect(screen.queryByRole("button", { name: "Remove" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Leave group" })).toBeNull();
    });

    it("prefers the display name sent with the participant", () => {
        setup({
            conversation: {
                ...GROUP,
                participants: [
                    { actor_id: "user:me", role: "creator", added_at: 1 },
                    {
                        actor_id: "user:leo",
                        role: "member",
                        added_at: 2,
                        display_name: "Leo From Server",
                    },
                ],
            },
            names: { "user:me": "Marina Souza", "user:bia": "Bia Costa" },
        });
        expect(screen.getByText("Leo From Server")).toBeInTheDocument();
        expect(screen.queryByText("leo")).toBeNull();
    });

    it("adds a colleague from the candidates", async () => {
        const user = userEvent.setup();
        const { onAdd } = setup();
        await user.selectOptions(screen.getByLabelText("Add colleague"), "user:carlos");
        await user.click(screen.getByRole("button", { name: "Add" }));

        expect(onAdd).toHaveBeenCalledWith("user:carlos");
    });
});
