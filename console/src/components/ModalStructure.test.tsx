
import { describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { StructureRecord } from "../api/structure";
import { waitForModalFocus } from "../testing/modal";
import { FakeServer, apiError } from "../testing/server";
import { ModalStructure } from "../components/ModalStructure";

const CATEGORY: StructureRecord = {
    id: "cat_1",
    org_id: "org_1",
    name: "Orthodontics",
    description: "Braces",
    status: "active",
    version: 2,
    created_at: 1_700_000_000_000,
    updated_at: 1_700_000_000_000,
};

function fieldName(): HTMLElement {
    return screen.getByRole("textbox", { name: "Name" });
}

describe("ModalStructure", () => {
    it("creates the category sending name and description and closes when done", async () => {
        const user = userEvent.setup();
        const onSave = vi.fn();
        const onClose = vi.fn();
        const created: StructureRecord = { ...CATEGORY, id: "cat_9", name: "Implants", description: "" };
        const server = new FakeServer()
            .respond("POST", "/admin/v1/orgs/org_1/categories", { status: 201, body: created })
            .install();

        render(
            <ModalStructure
                kind="category"
                org="org_1"
                opened
                registration={null}
                onClose={onClose}
                onSave={onSave}
            />,
        );
        await waitForModalFocus();

        await user.type(fieldName(), "Implants");
        await user.click(screen.getByRole("button", { name: "Create category" }));

        await waitFor(() => expect(onSave).toHaveBeenCalledWith(created));
        expect(onClose).toHaveBeenCalled();
        const [request] = server.callsFor("POST", "/categories");
        expect(request?.body).toEqual({ name: "Implants" });
    });

    it("the create-category title is 'New category' (the feminine form never leaks)", async () => {
        new FakeServer().install();
        render(
            <ModalStructure
                kind="category"
                org="org_1"
                opened
                registration={null}
                onClose={vi.fn()}
                onSave={vi.fn()}
            />,
        );
        expect(await screen.findByRole("dialog", { name: "New category" })).toBeInTheDocument();
    });

    it("an empty name does not call the API and shows the error on the Name field", async () => {
        const user = userEvent.setup();
        const server = new FakeServer().install();

        render(
            <ModalStructure
                kind="department"
                org="org_1"
                opened
                registration={null}
                onClose={vi.fn()}
                onSave={vi.fn()}
            />,
        );
        await waitForModalFocus();

        await user.click(screen.getByRole("button", { name: "Create department" }));

        expect(await screen.findByText("enter the department name")).toBeInTheDocument();
        expect(server.calls).toHaveLength(0);
    });

    it("a repeated name comes back from the API and appears on the Name field, with the real reason", async () => {
        const user = userEvent.setup();
        new FakeServer()
            .respond(
                "POST",
                "/departments",
                apiError(400, "validation_error", "field `name` is invalid", {
                    field: "name",
                    reason: "a record with this value already exists in this org",
                }),
            )
            .install();

        render(
            <ModalStructure
                kind="department"
                org="org_1"
                opened
                registration={null}
                onClose={vi.fn()}
                onSave={vi.fn()}
            />,
        );
        await waitForModalFocus();

        await user.type(fieldName(), "Finance");
        await user.click(screen.getByRole("button", { name: "Create department" }));

        expect(
            await screen.findByText("a record with this value already exists in this org"),
        ).toBeInTheDocument();
        expect(fieldName()).toHaveValue("Finance");
    });

    it("412 while editing re-reads the category, keeps what was typed and saves with the new version", async () => {
        const user = userEvent.setup();
        const onSave = vi.fn();
        const onClose = vi.fn();
        let attempt = 0;
        const server = new FakeServer()
            .respond("PATCH", "/categories/cat_1", () => {
                attempt += 1;
                if (attempt === 1) {
                    return apiError(412, "version_conflict", "changed since the read", {
                        current_version: 4,
                        expected_version: 2,
                    });
                }
                return {
                    status: 200,
                    body: { ...CATEGORY, name: "Typed Orthodontics", version: 5 },
                };
            })
            .respond("GET", "/categories/cat_1", {
                status: 200,
                body: { ...CATEGORY, name: "Orthodontics (someone else)", version: 4 },
            })
            .install();

        render(
            <ModalStructure
                kind="category"
                org="org_1"
                opened
                registration={CATEGORY}
                onClose={onClose}
                onSave={onSave}
            />,
        );
        await waitForModalFocus();

        await user.clear(fieldName());
        await user.type(fieldName(), "Typed Orthodontics");
        await user.click(screen.getByRole("button", { name: "Save changes" }));

        expect(await screen.findByText(/Someone else saved this category/)).toBeInTheDocument();
        expect(screen.getByText(/\(now at version 4\)/)).toBeInTheDocument();
        expect(fieldName()).toHaveValue("Typed Orthodontics");
        expect(onClose).not.toHaveBeenCalled();

        await user.click(screen.getByRole("button", { name: "Save changes" }));
        await waitFor(() => expect(onClose).toHaveBeenCalled());

        const patches = server.callsFor("PATCH", "/categories/cat_1");
        expect(patches[0]?.headers["if-match"]).toBe("2");
        expect(patches[1]?.headers["if-match"]).toBe("4");
        expect(patches[1]?.body).toMatchObject({
            name: "Typed Orthodontics",
            status: "active",
        });
        expect(onSave).toHaveBeenCalledWith(expect.objectContaining({ version: 5 }));
    });

    it("renders in en-US", async () => {
        const user = userEvent.setup();
        render(
            <ModalStructure
                kind="category"
                org="org_1"
                opened
                registration={CATEGORY}
                onClose={vi.fn()}
                onSave={vi.fn()}
            />,
        );
        await waitForModalFocus();

        expect(screen.getByRole("heading", { name: "Edit category" })).toBeInTheDocument();
        expect(screen.getByRole("option", { name: "Active" })).toBeInTheDocument();
        expect(screen.getByRole("option", { name: "Inactive" })).toBeInTheDocument();
        expect(screen.getByRole("option", { name: "Archived" })).toBeInTheDocument();

        await user.clear(screen.getByLabelText(/Name/i));
        await user.click(screen.getByRole("button", { name: "Save changes" }));
        expect(await screen.findByText("enter the category name")).toBeInTheDocument();

        expect(screen.getByRole("button", { name: "Save changes" })).toBeInTheDocument();
    });
});

