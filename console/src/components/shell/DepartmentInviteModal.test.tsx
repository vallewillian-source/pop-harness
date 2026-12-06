import { describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { DepartmentInviteModal } from "./DepartmentInviteModal";
import { FakeServer, apiError } from "../../testing/server";
import { waitForModalFocus } from "../../testing/modal";
import type { DepartmentInvite } from "../../api/departmentInvites";

const ORG = "org_1";

const INVITE: DepartmentInvite = {
    id: "inv_1",
    department_id: "dep_reception",
    department_name: "Reception",
    actor_id: "user:ana",
    invited_by: "user:marina",
    created_at: 1,
};

function build(onResolved = vi.fn(), onOpenChange = vi.fn()) {
    render(
        <DepartmentInviteModal
            org={ORG}
            invite={INVITE}
            open
            onOpenChange={onOpenChange}
            onResolved={onResolved}
        />,
    );
    return { onResolved, onOpenChange };
}

describe("DepartmentInviteModal", () => {
    it("names the department and accepts the invite", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/department-invites/inv_1/accept`, {
                status: 200,
                body: INVITE,
            })
            .install();
        const { onResolved, onOpenChange } = build();
        await waitForModalFocus();

        const dialog = await screen.findByRole("dialog", { name: "Invitation to Reception" });
        expect(
            within(dialog).getByText(/You were invited to join the Reception department/),
        ).toBeInTheDocument();

        await user.click(within(dialog).getByRole("button", { name: "Accept" }));

        await waitFor(() => expect(onResolved).toHaveBeenCalledTimes(1));
        expect(server.callsFor("POST", "/department-invites/inv_1/accept")).toHaveLength(1);
        expect(onOpenChange).toHaveBeenCalledWith(false);
    });

    it("declines the invite from the dialog", async () => {
        const user = userEvent.setup();
        const server = new FakeServer()
            .respond("POST", `/admin/v1/orgs/${ORG}/department-invites/inv_1/decline`, {
                status: 200,
                body: { id: "inv_1", declined: true },
            })
            .install();
        const { onResolved, onOpenChange } = build();
        await waitForModalFocus();

        await user.click(screen.getByRole("button", { name: "Decline" }));

        await waitFor(() => expect(onResolved).toHaveBeenCalledTimes(1));
        expect(server.callsFor("POST", "/department-invites/inv_1/decline")).toHaveLength(1);
        expect(onOpenChange).toHaveBeenCalledWith(false);
    });

    it("closes on Escape without answering", async () => {
        const onResolved = vi.fn();
        const onOpenChange = vi.fn();
        const { rerender } = render(
            <DepartmentInviteModal
                org={ORG}
                invite={INVITE}
                open={false}
                onOpenChange={onOpenChange}
                onResolved={onResolved}
            />,
        );
        rerender(
            <DepartmentInviteModal
                org={ORG}
                invite={INVITE}
                open
                onOpenChange={onOpenChange}
                onResolved={onResolved}
            />,
        );
        await waitForModalFocus();

        fireEvent.keyDown(document, { key: "Escape" });

        await waitFor(() => expect(onOpenChange).toHaveBeenCalled());
        expect(onOpenChange.mock.calls[0]?.[0]).toBe(false);
        expect(onResolved).not.toHaveBeenCalled();
    });

    it("shows the error and keeps the dialog open when the call fails", async () => {
        const user = userEvent.setup();
        new FakeServer()
            .respond(
                "POST",
                `/admin/v1/orgs/${ORG}/department-invites/inv_1/accept`,
                apiError(403, "forbidden", "only the invited actor accepts this invite"),
            )
            .install();
        const { onResolved, onOpenChange } = build();
        await waitForModalFocus();

        await user.click(screen.getByRole("button", { name: "Accept" }));

        expect(
            await screen.findByText("only the invited actor accepts this invite"),
        ).toBeInTheDocument();
        expect(onResolved).not.toHaveBeenCalled();
        expect(onOpenChange).not.toHaveBeenCalled();
    });
});
