import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearToasts } from "@sofacoding/sofa-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "../../api/client";
import type { DocumentFields } from "../../api/documentFields";
import { forceLocale, translate } from "../../i18n";
import { DocumentFieldsModal } from "./DocumentFieldsModal";
import { loadPdfDocument, type LoadedPdf, type PdfPageInfo } from "./pdf";

vi.mock("./pdf", () => {
    class MockPdfLoadError extends Error {
        readonly code: string;
        readonly cause: unknown;
        constructor(code: string, message: string, cause: unknown = null) {
            super(message);
            this.name = "PdfLoadError";
            this.code = code;
            this.cause = cause;
        }
    }
    return {
        loadPdfDocument: vi.fn(),
        PdfLoadError: MockPdfLoadError,
    };
});

const api = vi.hoisted(() => ({
    readDocumentFields: vi.fn(),
    readDocumentContent: vi.fn(),
    saveDocumentFields: vi.fn(),
    previewDocumentFields: vi.fn(),
}));

vi.mock("../../api/documentFields", () => api);

const ORG = "org_1";
const AGENT = "ag_1";
const FILE = { id: "arq_1", name: "proposal.pdf" };
const CONTENT = new Uint8Array([0x25, 0x50, 0x44, 0x46]);
const PDF_PAGES: PdfPageInfo[] = [
    { number: 1, width: 600, height: 800, rotation: 0 },
];

const READY: DocumentFields = {
    version: 3,
    status: "ready",
    reason: null,
    signed: false,
    pages: [{ number: 1, width: 600, height: 800 }],
    fields: [
        { key: "name", label: "Name", type: "text", page: 1, x: 0.1, y: 0.1, w: 0.3, h: 0.05 },
        { key: "consent", label: "Accept", type: "boolean", page: 1, x: 0.1, y: 0.2, w: 0.05, h: 0.04 },
    ],
    used_by: [],
};

function makePdf(pages: PdfPageInfo[]): LoadedPdf {
    return {
        info: { pageCount: pages.length, pages },
        renderPage: vi.fn().mockResolvedValue(undefined),
        destroy: vi.fn(),
    };
}

function renderModal(
    overrides: {
        readOnly?: boolean;
        onClose?: () => void;
    } = {},
) {
    return render(
        <DocumentFieldsModal
            open
            orgId={ORG}
            agentId={AGENT}
            file={FILE}
            readOnly={overrides.readOnly}
            onClose={overrides.onClose ?? (() => undefined)}
        />,
    );
}

async function settle() {
    for (let round = 0; round < 4; round += 1) {
        await act(async () => {
            await new Promise((resolve) => setTimeout(resolve, 20));
        });
    }
}

async function waitForEditor() {
    await settle();
    await waitFor(() => {
        expect(document.querySelector(".poph-doc-fields__page")).not.toBeNull();
        expect(document.querySelector(".poph-doc-fields__field")).not.toBeNull();
    });
}

function listItem(key: string): HTMLElement {
    const element = document.querySelector(`.poph-doc-fields__list-item[data-field-key="${key}"]`);
    if (!(element instanceof HTMLElement)) throw new Error(`missing list item ${key}`);
    return element;
}

function nameInput(): HTMLInputElement {
    const input = screen.getByLabelText("Field name");
    if (!(input instanceof HTMLInputElement)) throw new Error("missing name input");
    return input;
}

function saveButton(): HTMLElement {
    return screen.getByRole("button", { name: "Save" });
}

function renameTo(label: string) {
    fireEvent.click(listItem("name"));
    fireEvent.change(nameInput(), { target: { value: label } });
}

beforeEach(() => {
    vi.mocked(loadPdfDocument).mockReset();
    vi.mocked(loadPdfDocument).mockResolvedValue(makePdf(PDF_PAGES));
    api.readDocumentFields.mockReset();
    api.readDocumentContent.mockReset();
    api.saveDocumentFields.mockReset();
    api.previewDocumentFields.mockReset();
    api.readDocumentFields.mockResolvedValue(READY);
    api.readDocumentContent.mockResolvedValue(CONTENT);
});

afterEach(() => {
    clearToasts();
    document.documentElement.removeAttribute("data-theme");
});

describe("DocumentFieldsModal", () => {
    it("loads the fields and document content from the server", async () => {
        api.readDocumentFields.mockResolvedValue({
            ...READY,
            signed: true,
            used_by: [{ flow_id: "flow_1", name: "Proposal" }],
        });
        renderModal();
        await waitForEditor();

        expect(api.readDocumentFields).toHaveBeenCalledWith(ORG, AGENT, FILE.id);
        expect(api.readDocumentContent).toHaveBeenCalledWith(ORG, AGENT, FILE.id);
        expect(screen.getByText("proposal.pdf")).toBeInTheDocument();
        expect(screen.getByText("Fields (2)")).toBeInTheDocument();
        expect(
            screen.getByText("Used in 1 flow. Publish it again to apply the change."),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "This PDF has a digital signature. Filling the fields invalidates the signature.",
            ),
        ).toBeInTheDocument();
        expect(loadPdfDocument).toHaveBeenCalledWith(CONTENT);
    });

    it("shows the loading skeleton while the fields and content arrive", async () => {
        let resolveFields: (value: DocumentFields) => void = () => undefined;
        api.readDocumentFields.mockImplementation(
            () =>
                new Promise<DocumentFields>((resolve) => {
                    resolveFields = resolve;
                }),
        );
        renderModal();
        await screen.findByRole("dialog", { name: "Variable data" });
        expect(screen.getByRole("status", { name: "Loading document" })).toBeInTheDocument();
        expect(screen.getByRole("status", { name: "Loading fields" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
        expect(api.readDocumentContent).not.toHaveBeenCalled();

        await act(async () => {
            resolveFields(READY);
        });
        await waitForEditor();
        expect(api.readDocumentContent).toHaveBeenCalledWith(ORG, AGENT, FILE.id);
    });

    it.each([
        ["encrypted", "This PDF is password-protected. Upload a version without a password."],
        ["damaged", "This PDF could not be read. It may be damaged."],
        ["not_pdf", "This file is not a PDF."],
        ["too_many_pages", "This PDF has too many pages. The limit is 200 pages."],
    ])("explains the unsupported document reason %s", async (reason, message) => {
        api.readDocumentFields.mockResolvedValue({
            version: 1,
            status: "unsupported",
            reason,
            signed: false,
            pages: [],
            fields: [],
            used_by: [],
        });
        renderModal();
        await screen.findByRole("dialog", { name: "Variable data" });
        expect(await screen.findByText(message)).toBeInTheDocument();
        expect(api.readDocumentContent).not.toHaveBeenCalled();
        expect(screen.queryByRole("button", { name: "Text" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
    });

    it("saves with the read version, updates the version and announces flows", async () => {
        const saved: DocumentFields = {
            ...READY,
            version: 4,
            fields: [{ ...READY.fields[0]!, label: "Client" }, READY.fields[1]!],
            used_by: [{ flow_id: "flow_1", name: "Proposal" }],
        };
        api.saveDocumentFields.mockResolvedValue(saved);
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        renameTo("Client");
        await user.click(saveButton());

        await waitFor(() => {
            expect(api.saveDocumentFields).toHaveBeenCalledTimes(1);
        });
        const [org, agent, file, fields, version] = api.saveDocumentFields.mock.calls[0]!;
        expect(org).toBe(ORG);
        expect(agent).toBe(AGENT);
        expect(file).toBe(FILE.id);
        expect(version).toBe(3);
        expect(
            (fields as Array<{ key: string; label: string }>).find((item) => item.key === "name")
                ?.label,
        ).toBe("Client");
        expect(await screen.findByText("Variable data saved")).toBeInTheDocument();
        expect(
            screen.getByText("Used in 1 flow. Publish it again to apply the change."),
        ).toBeInTheDocument();

        await waitFor(() => {
            expect(screen.queryByText("Unsaved changes")).toBeNull();
        });
        await user.click(saveButton());
        await waitFor(() => {
            expect(api.saveDocumentFields).toHaveBeenCalledTimes(2);
        });
        expect(api.saveDocumentFields.mock.calls[1]?.[4]).toBe(4);
    });

    it("keeps the typed label on conflict and reloads the server version", async () => {
        api.saveDocumentFields.mockRejectedValue(
            new ApiError(412, "version_conflict", "old version", {
                expected_version: 3,
                current_version: 4,
            }),
        );
        const reloaded: DocumentFields = {
            ...READY,
            version: 5,
            fields: [{ ...READY.fields[0]!, label: "Server name" }, READY.fields[1]!],
        };
        api.readDocumentFields.mockResolvedValueOnce(READY).mockResolvedValueOnce(reloaded);
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        renameTo("Client");
        await user.click(saveButton());
        await settle();
        expect(await screen.findByText("Someone else changed these fields.")).toBeInTheDocument();
        expect(nameInput()).toHaveValue("Client");
        expect(saveButton()).toBeDisabled();

        await user.click(screen.getByRole("button", { name: "Reload" }));
        await settle();
        await waitFor(() => {
            expect(listItem("name")).toHaveTextContent("Server name");
        });
        fireEvent.click(listItem("name"));
        expect(nameInput()).toHaveValue("Server name");
        expect(screen.queryByText("Someone else changed these fields.")).toBeNull();
        expect(api.readDocumentFields).toHaveBeenCalledTimes(2);
        expect(api.saveDocumentFields).toHaveBeenCalledTimes(1);
    });

    it("keeps the typed label on network error and retries the save", async () => {
        api.saveDocumentFields
            .mockRejectedValueOnce(new ApiError(0, "network", "offline"))
            .mockResolvedValueOnce({ ...READY, version: 4 });
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        renameTo("Client");
        await user.click(saveButton());

        expect(await screen.findByText("Could not save the fields")).toBeInTheDocument();
        expect(
            screen.getByText("The connection failed. Nothing was lost; try again."),
        ).toBeInTheDocument();
        expect(nameInput()).toHaveValue("Client");

        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() => {
            expect(api.saveDocumentFields).toHaveBeenCalledTimes(2);
        });
        expect(await screen.findByText("Variable data saved")).toBeInTheDocument();
        expect(api.saveDocumentFields.mock.calls[1]?.[4]).toBe(3);
    });

    it("shows a localized error when saving is not allowed", async () => {
        api.saveDocumentFields.mockRejectedValue(
            new ApiError(403, "forbidden", "this token's access level does not allow this action"),
        );
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        await user.click(saveButton());
        expect(
            await screen.findByText("You do not have permission to change this document."),
        ).toBeInTheDocument();
        expect(screen.getByText("Fields (2)")).toBeInTheDocument();
    });

    it("shows the load error with a retry that loads the document", async () => {
        api.readDocumentFields
            .mockRejectedValueOnce(new ApiError(0, "network", "offline"))
            .mockResolvedValueOnce(READY);
        const user = userEvent.setup();
        renderModal();

        expect(await screen.findByText("Could not load the fields")).toBeInTheDocument();
        expect(
            screen.getByText("The connection failed. Nothing was changed; try again."),
        ).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitForEditor();
        expect(api.readDocumentFields).toHaveBeenCalledTimes(2);
    });

    it("runs the preview route with the current unsaved edits and editable sample values", async () => {
        const previewBytes = new Uint8Array([0x25, 0x50, 0x44, 0x46, 0x2d, 0x31]);
        api.previewDocumentFields.mockResolvedValue(previewBytes);
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        renameTo("Client");
        await user.click(screen.getByRole("button", { name: "Preview" }));
        const preview = await screen.findByRole("dialog", { name: "Document preview" });
        await waitFor(() => {
            expect(api.previewDocumentFields).toHaveBeenCalledWith(
                ORG,
                AGENT,
                FILE.id,
                [{ ...READY.fields[0]!, label: "Client" }, READY.fields[1]!],
                { name: "Client", consent: true },
            );
        });
        expect(api.saveDocumentFields).not.toHaveBeenCalled();
        const sampleInput = within(preview).getByLabelText("Client");
        expect(sampleInput).toHaveValue("Client");
        expect(within(preview).getByLabelText("Accept")).toBeChecked();
        await waitFor(() => {
            expect(document.querySelector(".poph-doc-preview__pages")).not.toBeNull();
        });
        await waitFor(() => {
            expect(loadPdfDocument).toHaveBeenCalledWith(previewBytes);
        });

        fireEvent.change(sampleInput, { target: { value: "Proposal" } });
        await waitFor(() => {
            const calls = api.previewDocumentFields.mock.calls;
            expect(calls.at(-1)?.[4]).toEqual({ name: "Proposal", consent: true });
        });

        await user.click(within(preview).getByRole("button", { name: "Back to editing" }));
        await waitFor(() => {
            expect(screen.queryByRole("dialog", { name: "Document preview" })).toBeNull();
        });
        expect(nameInput()).toHaveValue("Client");
        expect(api.saveDocumentFields).not.toHaveBeenCalled();
    });

    it("previews a new unsaved field with its key derived from the name and does not save", async () => {
        const previewBytes = new Uint8Array([0x25, 0x50, 0x44, 0x46, 0x2d, 0x31]);
        api.previewDocumentFields.mockResolvedValue(previewBytes);
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        fireEvent.keyDown(document.activeElement ?? document.body, { key: "t" });
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });
        await waitFor(() => {
            expect(document.querySelectorAll(".poph-doc-fields__field")).toHaveLength(3);
        });
        expect(nameInput()).toHaveFocus();
        fireEvent.change(nameInput(), { target: { value: "Nome" } });

        await user.click(screen.getByRole("button", { name: "Preview" }));
        await screen.findByRole("dialog", { name: "Document preview" });
        await waitFor(() => {
            const call = api.previewDocumentFields.mock.calls.at(-1);
            expect(call?.[0]).toBe(ORG);
            expect(call?.[1]).toBe(AGENT);
            expect(call?.[2]).toBe(FILE.id);
            const fields = call?.[3] as Array<{ key: string; label: string; type: string }>;
            expect(fields.find((field) => field.label === "Nome")).toMatchObject({
                key: "nome",
                label: "Nome",
                type: "text",
                page: 1,
            });
            expect(call?.[4]).toMatchObject({ name: "Name", consent: true, ["nome"]: "Nome" });
        });
        expect(api.saveDocumentFields).not.toHaveBeenCalled();
    });

    it("names the field that does not fit in the preview", async () => {
        api.previewDocumentFields.mockRejectedValue(
            new ApiError(422, "text_does_not_fit", "text does not fit", { fields: ["name"] }),
        );
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        await user.click(screen.getByRole("button", { name: "Preview" }));
        expect(
            await screen.findByText("The text does not fit in the field Name."),
        ).toBeInTheDocument();
        expect(screen.getByText("Text does not fit")).toBeInTheDocument();
    });

    it("retries a failed preview request", async () => {
        const previewBytes = new Uint8Array([0x25, 0x50, 0x44, 0x46]);
        api.previewDocumentFields
            .mockRejectedValueOnce(new ApiError(0, "network", "offline"))
            .mockResolvedValueOnce(previewBytes);
        const user = userEvent.setup();
        renderModal();
        await waitForEditor();

        await user.click(screen.getByRole("button", { name: "Preview" }));
        expect(
            await screen.findByText("Could not generate the preview"),
        ).toBeInTheDocument();
        expect(
            screen.getByText("The connection failed. Nothing was lost; try again."),
        ).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: "Try again" }));
        await waitFor(() => {
            expect(api.previewDocumentFields).toHaveBeenCalledTimes(2);
        });
        await waitFor(() => {
            expect(document.querySelector(".poph-doc-preview__pages")).not.toBeNull();
        });
    });

    it("opens in read-only mode without editing or saving", async () => {
        renderModal({ readOnly: true });
        await waitForEditor();

        expect(screen.getByText("Read only")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Preview" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Text" })).toBeNull();
        expect(screen.getByText("Fields (2)")).toBeInTheDocument();
    });

    it("asks before discarding through the modal close action", async () => {
        const onClose = vi.fn();
        const user = userEvent.setup();
        renderModal({ onClose });
        await waitForEditor();

        renameTo("Client");
        const dialog = screen.getByRole("dialog", { name: "Variable data" });
        await user.click(within(dialog).getByRole("button", { name: "Close" }));
        const confirm = await screen.findByRole("dialog", { name: "Discard changes?" });
        await user.click(within(confirm).getByRole("button", { name: "Keep editing" }));
        expect(nameInput()).toHaveValue("Client");
        expect(onClose).not.toHaveBeenCalled();

        await user.click(within(dialog).getByRole("button", { name: "Close" }));
        const again = await screen.findByRole("dialog", { name: "Discard changes?" });
        await user.click(within(again).getByRole("button", { name: "Discard" }));
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("renders the Portuguese catalogue texts", async () => {
        forceLocale("pt-BR");
        renderModal();
        await waitForEditor();
        expect(
            screen.getByRole("dialog", { name: translate("documentFields.title") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("documentFields.preview") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("documentFields.save") }),
        ).toBeInTheDocument();
    });
});
