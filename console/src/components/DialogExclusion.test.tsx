
import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { deleteOrg } from "../api/orgs";
import { DialogExclusion } from "../components/DialogExclusion";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";

function build(onConfirm: (force: boolean) => Promise<void>, onDelete = vi.fn(), onClose = vi.fn()) {
    return render(
        <DialogExclusion
            opened
            onClose={onClose}
            title="Delete organization?"
            description="The organization and everything inside it leave the system."
            resource="old-shop"
            labelResource="organization slug"
            labelConfirm="Delete organization"
            allowForce
            labelForce="Also delete the content"
            onConfirm={onConfirm}
            onDelete={onDelete}
        />,
    );
}

describe("DialogExclusion", () => {
    it("only enables the button when the typed slug is exact", async () => {
        const user = userEvent.setup();
        build(vi.fn().mockResolvedValue(undefined));
        await waitForModalFocus();

        const confirm = screen.getByRole("button", { name: "Delete organization" });
        expect(confirm).toBeDisabled();

        await user.type(screen.getByLabelText(/Type/i), "old");
        expect(confirm).toBeDisabled();

        await user.clear(screen.getByLabelText(/Type/i));
        await user.type(screen.getByLabelText(/Type/i), "old-shop");
        expect(confirm).toBeEnabled();
    });

    it("shows the API refusal for content (409) and unlocks the force option", async () => {
        const user = userEvent.setup();
        const onConfirm = vi
            .fn()
            .mockRejectedValueOnce(
                Object.assign(new Error("the organization has agents; use force"), {
                    name: "ApiError",
                }),
            )
            .mockResolvedValueOnce(undefined);
        build(onConfirm);
        await waitForModalFocus();

        await user.type(screen.getByLabelText(/Type/i), "old-shop");
        await user.click(screen.getByRole("button", { name: "Delete organization" }));

        expect(await screen.findByText("the organization has agents; use force")).toBeInTheDocument();
        expect(screen.getByRole("checkbox")).toBeInTheDocument();
    });

    it("confirms without force, gets 409 from the real API and then deletes with ?force=true", async () => {
        const user = userEvent.setup();
        const onDelete = vi.fn();
        const onClose = vi.fn();
        const server = new FakeServer()
            .respond("DELETE", "/admin/v1/orgs/org_1", (call) =>
                call.url.includes("force=true")
                    ? { status: 204 }
                    : apiError(409, "conflict", "the organization has agents; confirm with force"),
            )
            .install();

        build((force) => deleteOrg("org_1", force), onDelete, onClose);
        await waitForModalFocus();
        await user.type(screen.getByLabelText(/Type/i), "old-shop");
        await user.click(screen.getByRole("button", { name: "Delete organization" }));

        expect(
            await screen.findByText("the organization has agents; confirm with force"),
        ).toBeInTheDocument();

        await user.click(screen.getByRole("checkbox"));
        await user.click(screen.getByRole("button", { name: "Delete organization" }));

        await waitFor(() => expect(onDelete).toHaveBeenCalled());
        expect(onClose).toHaveBeenCalled();
        const requests = server.callsFor("DELETE", "/admin/v1/orgs/org_1");
        expect(requests).toHaveLength(2);
        expect(requests[0]?.url).not.toContain("force=true");
        expect(requests[1]?.url).toContain("force=true");
    });
});

describe("DialogExclusion labels", () => {
    it("translates the labels, the typing lock and the refusal", async () => {
        const user = userEvent.setup();
        const onConfirm = vi.fn().mockRejectedValueOnce(new Error("the organization has agents"));

        render(
            <DialogExclusion
                opened
                onClose={vi.fn()}
                title="Delete organization?"
                description="The organization leaves the system."
                resource="old-shop"
                labelResource="organization slug"
                labelConfirm="Delete organization"
                allowForce
                onConfirm={onConfirm}
            />,
        );
        await waitForModalFocus();

        expect(screen.getByRole("dialog")).toHaveAccessibleName("Delete organization?");
        expect(screen.getByText("organization slug", { exact: false })).toBeInTheDocument();
        expect(screen.getByRole("checkbox")).toHaveAccessibleName(
            /Also delete this organization's content/,
        );
        expect(screen.getByRole("button", { name: "Delete organization" })).toBeDisabled();

        await user.type(screen.getByLabelText(/Type/i), "old-shop");
        expect(screen.getByRole("button", { name: "Delete organization" })).toBeEnabled();

        await user.click(screen.getByRole("button", { name: "Delete organization" }));

        expect(await screen.findByText("The deletion was refused")).toBeInTheDocument();
        expect(screen.getByText("the organization has agents")).toBeInTheDocument();
    });
});
