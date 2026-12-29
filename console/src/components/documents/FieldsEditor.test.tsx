import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { clearToasts } from "@sofacoding/sofa-ui";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { forceLocale, translate } from "../../i18n";
import { FieldsEditor, type FieldsEditorProps } from "./FieldsEditor";
import {
    PdfLoadError,
    loadPdfDocument,
    type LoadedPdf,
    type PdfPageInfo,
} from "./pdf";
import type { DocumentField } from "./fieldState";
import { waitForModalFocus } from "../../testing/modal";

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

const SOURCE = "/files/proposal.pdf";
const PAGES: PageInfoList = [
    { number: 1, width: 600, height: 800, rotation: 0 },
    { number: 2, width: 600, height: 800, rotation: 0 },
];

type PageInfoList = PdfPageInfo[];

const FIELDS: DocumentField[] = [
    { key: "nome", label: "Name", type: "text", page: 1, x: 0.1, y: 0.1, w: 0.3, h: 0.05 },
    { key: "cpf", label: "Tax ID", type: "text", page: 1, x: 0.1, y: 0.2, w: 0.3, h: 0.05 },
    { key: "aceite", label: "Consent", type: "boolean", page: 1, x: 0.1, y: 0.3, w: 0.05, h: 0.04 },
];

function makePdf(pages: PdfPageInfo[]): LoadedPdf {
    return {
        info: { pageCount: pages.length, pages },
        renderPage: vi.fn().mockResolvedValue(undefined),
        destroy: vi.fn(),
    };
}

function loadPages(pages: PdfPageInfo[] = PAGES.slice(0, 1)) {
    vi.mocked(loadPdfDocument).mockResolvedValue(makePdf(pages));
}

function baseProps(overrides: Partial<FieldsEditorProps> = {}): FieldsEditorProps {
    return {
        fileName: "proposal.pdf",
        source: SOURCE,
        initialFields: FIELDS,
        version: 3,
        onSave: vi.fn(),
        ...overrides,
    };
}

async function waitForPages() {
    await screen.findByRole("dialog");
    await waitForModalFocus();
    await waitFor(() => {
        expect(document.querySelector(".poph-doc-fields__page")).not.toBeNull();
    });
}

async function waitForEditor() {
    await waitForPages();
    await waitFor(() => {
        expect(document.querySelector(".poph-doc-fields__field")).not.toBeNull();
    });
}

function fieldBox(key: string): HTMLElement {
    const element = document.querySelector(
        `.poph-doc-fields__field[data-field-key="${key}"]`,
    );
    if (!(element instanceof HTMLElement)) throw new Error(`missing field ${key}`);
    return element;
}

function fieldBoxes(): HTMLElement[] {
    return Array.from(document.querySelectorAll(".poph-doc-fields__field")).filter(
        (element): element is HTMLElement => element instanceof HTMLElement,
    );
}

function listItem(key: string): HTMLElement {
    const element = document.querySelector(
        `.poph-doc-fields__list-item[data-field-key="${key}"]`,
    );
    if (!(element instanceof HTMLElement)) throw new Error(`missing list item ${key}`);
    return element;
}

function focusField(key: string) {
    act(() => {
        fieldBox(key).focus();
    });
}

function nameInput(): HTMLInputElement {
    const input = screen.getByLabelText("Field name");
    if (!(input instanceof HTMLInputElement)) throw new Error("missing name input");
    return input;
}

function saveButton(): HTMLElement {
    return screen.getByRole("button", { name: "Save" });
}

function savePayload(onSave: ReturnType<typeof vi.fn>) {
    fireEvent.click(saveButton());
    expect(onSave).toHaveBeenCalled();
    return onSave.mock.calls.at(-1)?.[0] as {
        fields: DocumentField[];
        version: number;
    };
}

function byKey(fields: DocumentField[], key: string): DocumentField {
    const field = fields.find((item) => item.key === key);
    if (field === undefined) throw new Error(`missing saved field ${key}`);
    return field;
}

function drag(startX: number, startY: number, endX: number, endY: number, pointerId = 1) {
    const layer = document.querySelector(".poph-doc-fields__draw-layer");
    if (!(layer instanceof HTMLElement)) throw new Error("missing draw layer");
    fireEvent.pointerDown(layer, {
        clientX: startX,
        clientY: startY,
        button: 0,
        pointerId,
    });
    fireEvent.pointerMove(window, { clientX: endX, clientY: endY, pointerId });
    fireEvent.pointerUp(window, { pointerId });
}

class PointerEventPolyfill extends MouseEvent {
    readonly pointerId: number;
    readonly pointerType: string;

    constructor(type: string, params: PointerEventInit = {}) {
        super(type, params);
        this.pointerId = params.pointerId ?? 0;
        this.pointerType = params.pointerType ?? "mouse";
    }
}

beforeEach(() => {
    vi.stubGlobal("PointerEvent", PointerEventPolyfill);
    vi.mocked(loadPdfDocument).mockReset();
    loadPages();
});

afterEach(() => {
    clearToasts();
    document.documentElement.removeAttribute("data-theme");
});

describe("FieldsEditor", () => {
    it("shows the document, field list, panel and toolbar", async () => {
        render(<FieldsEditor {...baseProps()} />);
        await waitForEditor();

        expect(screen.getByRole("dialog", { name: "Variable data" })).toBeInTheDocument();
        expect(screen.getByText("proposal.pdf")).toBeInTheDocument();
        expect(screen.getByText("Fields (3)")).toBeInTheDocument();
        expect(fieldBoxes()).toHaveLength(3);
        expect(screen.getByRole("button", { name: "Select" })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        expect(screen.getByRole("button", { name: "Text" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Mark" })).toBeInTheDocument();
        expect(screen.getByText("1 of 1")).toBeInTheDocument();
        expect(screen.getByText("100%")).toBeInTheDocument();
    });

    it("creates a field by dragging on the page and returns to Select", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.click(screen.getByRole("button", { name: "Text" }));
        drag(60, 80, 300, 240);

        await waitFor(() => expect(fieldBoxes()).toHaveLength(4));
        expect(screen.getByRole("button", { name: "Select" })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        expect(nameInput()).toHaveFocus();
        expect(nameInput()).toHaveValue("Field 1");
        expect(screen.getByText("Unsaved changes")).toBeInTheDocument();

        const payload = savePayload(onSave);
        const created = byKey(payload.fields, "field_1");
        expect(created.page).toBe(1);
        expect(created.type).toBe("text");
        expect(created.x).toBeCloseTo(0.1, 6);
        expect(created.y).toBeCloseTo(0.1, 6);
        expect(created.w).toBeCloseTo(0.4, 6);
        expect(created.h).toBeCloseTo(0.2, 6);
        expect(payload.version).toBe(3);
    });

    it("creates a default sized field on a click without a drag", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.click(screen.getByRole("button", { name: "Text" }));
        drag(300, 400, 300, 400);

        await waitFor(() => expect(fieldBoxes()).toHaveLength(4));
        const created = byKey(savePayload(onSave).fields, "field_1");
        expect(created.w).toBeCloseTo(140 / 600, 6);
        expect(created.h).toBeCloseTo(20 / 800, 6);
        expect(created.x).toBeCloseTo(0.5 - 140 / 1200, 6);
        expect(created.y).toBeCloseTo(0.5 - 20 / 1600, 6);
    });

    it("clamps dragged fields to the page and to the minimum sizes", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.click(screen.getByRole("button", { name: "Text" }));
        drag(60, 80, 65, 85);
        await waitFor(() => expect(fieldBoxes()).toHaveLength(4));
        let saved = byKey(savePayload(onSave).fields, "field_1");
        expect(saved.w).toBeCloseTo(12 / 600, 6);
        expect(saved.h).toBeCloseTo(10 / 800, 6);

        fireEvent.click(screen.getByRole("button", { name: "Mark" }));
        drag(300, 400, 305, 405);
        await waitFor(() => expect(fieldBoxes()).toHaveLength(5));
        saved = byKey(savePayload(onSave).fields, "field_2");
        expect(saved.type).toBe("boolean");
        expect(saved.w).toBeCloseTo(8 / 600, 6);
        expect(saved.h).toBeCloseTo(8 / 800, 6);

        fireEvent.click(screen.getByRole("button", { name: "Text" }));
        drag(100, 100, 900, 1200);
        await waitFor(() => expect(fieldBoxes()).toHaveLength(6));
        saved = byKey(savePayload(onSave).fields, "field_3");
        expect(saved.x).toBeGreaterThanOrEqual(0);
        expect(saved.y).toBeGreaterThanOrEqual(0);
        expect(saved.x + saved.w).toBeLessThanOrEqual(1);
        expect(saved.y + saved.h).toBeLessThanOrEqual(1);
    });

    it("creates a centered text field with T then Enter", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.keyDown(document.activeElement ?? document.body, { key: "t" });
        expect(screen.getByRole("button", { name: "Text" })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });

        await waitFor(() => expect(fieldBoxes()).toHaveLength(4));
        expect(nameInput()).toHaveFocus();
        const created = byKey(savePayload(onSave).fields, "field_1");
        expect(created.x).toBeCloseTo(0.5 - 140 / 1200, 6);
        expect(created.y).toBeCloseTo(0.5 - 20 / 1600, 6);
    });

    it("creates a centered mark field with M then Enter and minimum sizes", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.keyDown(document.activeElement ?? document.body, { key: "m" });
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });
        await waitFor(() => expect(fieldBoxes()).toHaveLength(4));
        const created = byKey(savePayload(onSave).fields, "field_1");
        expect(created.type).toBe("boolean");
        expect(created.w).toBeCloseTo(18 / 600, 6);
        expect(created.h).toBeCloseTo(18 / 800, 6);
    });

    it("creates a text field from the empty invitation", async () => {
        render(<FieldsEditor {...baseProps({ initialFields: [] })} />);
        await waitForPages();

        expect(
            screen.getByText("Drag on the document to create the first field"),
        ).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Add text field" }));
        await waitFor(() => expect(fieldBoxes()).toHaveLength(1));
        expect(
            screen.queryByText("Drag on the document to create the first field"),
        ).toBeNull();
        expect(nameInput()).toHaveFocus();
        expect(nameInput()).toHaveValue("Field 1");
    });

    it("moves a field by dragging and by keyboard and announces positions", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.pointerDown(fieldBox("nome"), {
            clientX: 100,
            clientY: 100,
            button: 0,
            pointerId: 1,
        });
        fireEvent.pointerMove(window, { clientX: 160, clientY: 140, pointerId: 1 });
        fireEvent.pointerUp(window, { pointerId: 1 });

        await waitFor(() => {
            expect(screen.getByText(/Field Name moved to 20% across and 15%/)).toBeInTheDocument();
        });
        let saved = byKey(savePayload(onSave).fields, "nome");
        expect(saved.x).toBeCloseTo(0.2, 6);
        expect(saved.y).toBeCloseTo(0.15, 6);

        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowRight" });
        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowDown", shiftKey: true });
        saved = byKey(savePayload(onSave).fields, "nome");
        expect(saved.x).toBeCloseTo(0.2 + 1 / 600, 6);
        expect(saved.y).toBeCloseTo(0.15 + 10 / 800, 6);
        expect(screen.getByText(/moved to 20% across and 16%/)).toBeInTheDocument();
    });

    it("resizes with the eight handles, keyboard, minimum size and one history step", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.pointerDown(fieldBox("nome"), {
            clientX: 50,
            clientY: 50,
            button: 0,
            pointerId: 1,
        });
        fireEvent.pointerUp(window, { pointerId: 1 });
        expect(fieldBox("nome").querySelectorAll("[data-handle]")).toHaveLength(8);

        const handle = fieldBox("nome").querySelector('[data-handle="se"]');
        expect(handle).not.toBeNull();
        fireEvent.pointerDown(handle as HTMLElement, {
            clientX: 10,
            clientY: 10,
            button: 0,
            pointerId: 2,
        });
        fireEvent.pointerMove(window, { clientX: 70, clientY: 50, pointerId: 2 });
        fireEvent.pointerUp(window, { pointerId: 2 });

        await waitFor(() => {
            expect(screen.getByText(/Field Name resized to 40% width and 10% height/)).toBeInTheDocument();
        });
        let saved = byKey(savePayload(onSave).fields, "nome");
        expect(saved.w).toBeCloseTo(0.4, 6);
        expect(saved.h).toBeCloseTo(0.1, 6);

        fireEvent.click(screen.getByRole("button", { name: "Undo" }));
        saved = byKey(savePayload(onSave).fields, "nome");
        expect(saved.w).toBeCloseTo(0.3, 6);
        expect(saved.h).toBeCloseTo(0.05, 6);
        expect(screen.getByRole("button", { name: "Redo" })).toBeEnabled();

        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowRight", altKey: true });
        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowLeft", altKey: true });
        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowLeft", altKey: true });
        saved = byKey(savePayload(onSave).fields, "nome");
        expect(saved.w).toBeCloseTo(0.3 - 1 / 600, 6);
    });

    it("tabs through fields in page order and selects on focus", async () => {
        const user = userEvent.setup();
        render(<FieldsEditor {...baseProps()} />);
        await waitForEditor();

        focusField("nome");
        expect(nameInput()).toHaveValue("Name");
        await user.tab();
        expect(document.activeElement).toBe(fieldBox("cpf"));
        expect(nameInput()).toHaveValue("Tax ID");
        expect(screen.getByText("Field Tax ID selected.")).toBeInTheDocument();
    });

    it("focuses the name on Enter, renames keeping the key and changes the type", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        focusField("nome");
        fireEvent.keyDown(fieldBox("nome"), { key: "Enter" });
        expect(nameInput()).toHaveFocus();

        fireEvent.change(nameInput(), { target: { value: "Client" } });
        fireEvent.blur(nameInput());
        expect(nameInput()).toHaveValue("Client");

        fireEvent.change(screen.getByLabelText("Type"), { target: { value: "boolean" } });
        const saved = byKey(savePayload(onSave).fields, "nome");
        expect(saved.key).toBe("nome");
        expect(saved.label).toBe("Client");
        expect(saved.type).toBe("boolean");
    });

    it("shows empty and duplicate name errors and Save moves to the first error", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        fireEvent.click(listItem("cpf"));
        fireEvent.change(nameInput(), { target: { value: "" } });
        expect(screen.getByText("Field name cannot be empty.")).toBeInTheDocument();
        fireEvent.click(saveButton());
        expect(onSave).not.toHaveBeenCalled();
        expect(nameInput()).toHaveFocus();

        fireEvent.change(nameInput(), { target: { value: "Name" } });
        expect(screen.getByText("A field with this name already exists.")).toBeInTheDocument();
        fireEvent.click(saveButton());
        expect(onSave).not.toHaveBeenCalled();
        expect(nameInput()).toHaveFocus();
        expect(nameInput()).toHaveValue("Name");

        expect(nameInput()).toHaveValue("Name");
        expect(listItem("nome")).toHaveAttribute("aria-pressed", "true");

        fireEvent.click(listItem("cpf"));
        fireEvent.change(nameInput(), { target: { value: "Document" } });
        expect(screen.queryByText("A field with this name already exists.")).toBeNull();
        const saved = savePayload(onSave);
        expect(byKey(saved.fields, "nome").label).toBe("Name");
        expect(byKey(saved.fields, "cpf").label).toBe("Document");
    });

    it("supports undo and redo from the toolbar and keyboard", async () => {
        render(<FieldsEditor {...baseProps()} />);
        await waitForEditor();

        fireEvent.click(listItem("nome"));
        expect(screen.getByRole("button", { name: "Undo" })).toBeDisabled();
        fireEvent.change(nameInput(), { target: { value: "Client" } });
        expect(screen.getByRole("button", { name: "Undo" })).toBeEnabled();
        expect(screen.getByRole("button", { name: "Redo" })).toBeDisabled();

        fireEvent.click(screen.getByRole("button", { name: "Undo" }));
        expect(nameInput()).toHaveValue("Name");
        expect(screen.getByRole("button", { name: "Redo" })).toBeEnabled();

        fireEvent.click(screen.getByRole("button", { name: "Redo" }));
        expect(nameInput()).toHaveValue("Client");

        fireEvent.keyDown(document.activeElement ?? document.body, {
            key: "z",
            ctrlKey: true,
        });
        expect(nameInput()).toHaveValue("Name");
        fireEvent.keyDown(document.activeElement ?? document.body, {
            key: "Z",
            ctrlKey: true,
            shiftKey: true,
        });
        expect(nameInput()).toHaveValue("Client");
    });

    it("deletes with Delete and restores with undo", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave })} />);
        await waitForEditor();

        focusField("cpf");
        fireEvent.keyDown(fieldBox("cpf"), { key: "Delete" });
        await waitFor(() => expect(fieldBoxes()).toHaveLength(2));
        expect(screen.getByText("No field selected.")).toBeInTheDocument();
        expect(byKey(savePayload(onSave).fields, "nome")).toBeDefined();
        expect(savePayload(onSave).fields.some((field) => field.key === "cpf")).toBe(false);

        fireEvent.keyDown(document.activeElement ?? document.body, {
            key: "z",
            ctrlKey: true,
        });
        await waitFor(() => expect(fieldBoxes()).toHaveLength(3));
    });

    it("zooms from 50% to 300%, fits the page and resets with Ctrl+0", async () => {
        render(<FieldsEditor {...baseProps()} />);
        await waitForEditor();

        fireEvent.click(screen.getByRole("button", { name: "Zoom in" }));
        expect(screen.getByText("125%")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Zoom out" }));
        expect(screen.getByText("100%")).toBeInTheDocument();

        for (let index = 0; index < 12; index += 1) {
            fireEvent.keyDown(document.activeElement ?? document.body, {
                key: "+",
                ctrlKey: true,
            });
        }
        expect(screen.getByText("300%")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Zoom in" })).toBeDisabled();

        for (let index = 0; index < 20; index += 1) {
            fireEvent.keyDown(document.activeElement ?? document.body, {
                key: "-",
                ctrlKey: true,
            });
        }
        expect(screen.getByText("50%")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Zoom out" })).toBeDisabled();

        fireEvent.keyDown(document.activeElement ?? document.body, {
            key: "0",
            ctrlKey: true,
        });
        expect(screen.getByText("100%")).toBeInTheDocument();

        const container = document.querySelector(".poph-pdf-pages");
        if (!(container instanceof HTMLElement)) throw new Error("missing pages container");
        Object.defineProperty(container, "clientWidth", { configurable: true, value: 332 });
        fireEvent.click(screen.getByRole("button", { name: "Fit" }));
        expect(screen.getByText("50%")).toBeInTheDocument();
    });

    it("navigates pages and creates on the active page", async () => {
        loadPages(PAGES);
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave, initialFields: FIELDS.slice(0, 1) })} />);
        await waitForEditor();

        expect(screen.getByRole("button", { name: "Previous page" })).toBeDisabled();
        const container = document.querySelector(".poph-pdf-pages");
        if (!(container instanceof HTMLElement)) throw new Error("missing pages container");
        Object.defineProperty(container, "clientHeight", { configurable: true, value: 700 });

        fireEvent.click(screen.getByRole("button", { name: "Next page" }));
        await waitFor(() => expect(screen.getByText("2 of 2")).toBeInTheDocument());
        expect(screen.getByRole("button", { name: "Next page" })).toBeDisabled();

        fireEvent.keyDown(document.activeElement ?? document.body, { key: "t" });
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });
        await waitFor(() => expect(fieldBoxes().length).toBeGreaterThanOrEqual(2));
        const created = savePayload(onSave).fields.find((field) => field.key === "field_1");
        expect(created?.page).toBe(2);

        fireEvent.click(screen.getByRole("button", { name: "Previous page" }));
        await waitFor(() => expect(screen.getByText("1 of 2")).toBeInTheDocument());
    });

    it("warns discretely when the selected field overlaps another", async () => {
        const overlapping: DocumentField[] = [
            { key: "a", label: "Alpha", type: "text", page: 1, x: 0.1, y: 0.1, w: 0.3, h: 0.1 },
            { key: "b", label: "Beta", type: "text", page: 1, x: 0.2, y: 0.15, w: 0.3, h: 0.1 },
        ];
        render(<FieldsEditor {...baseProps({ initialFields: overlapping })} />);
        await waitForEditor();

        fireEvent.click(listItem("a"));
        expect(screen.getByText("Overlapping Beta")).toBeInTheDocument();
        fireEvent.click(listItem("b"));
        expect(screen.getByText("Overlapping Alpha")).toBeInTheDocument();
    });

    it("blocks editing in read-only mode but keeps pages and list visible", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave, readOnly: true })} />);
        await waitForEditor();

        expect(screen.getByText("Read only")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Text" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Mark" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Undo" })).toBeNull();
        expect(screen.queryByRole("button", { name: "Save" })).toBeNull();
        expect(screen.queryByLabelText("Field name")).toBeNull();
        expect(document.querySelectorAll(".poph-doc-fields__field")).toHaveLength(3);
        expect(screen.getByText("Fields (3)")).toBeInTheDocument();

        focusField("nome");
        expect(fieldBox("nome").querySelectorAll("[data-handle]")).toHaveLength(0);
        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowRight" });
        expect(fieldBox("nome").style.left).toBe("10%");
        expect(onSave).not.toHaveBeenCalled();
    });

    it("shows the loading skeleton with a disabled toolbar", async () => {
        render(<FieldsEditor {...baseProps({ loading: true })} />);
        await screen.findByRole("dialog", { name: "Variable data" });
        expect(screen.getByRole("status", { name: "Loading document" })).toBeInTheDocument();
        expect(screen.getByRole("status", { name: "Loading fields" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Text" })).toBeDisabled();
        expect(screen.getByRole("button", { name: "Select" })).toBeDisabled();
        expect(screen.getByRole("button", { name: "Zoom in" })).toBeDisabled();
        expect(loadPdfDocument).not.toHaveBeenCalled();
    });

    it("locks editing and shows progress while saving", async () => {
        render(<FieldsEditor {...baseProps({ saveState: "saving" })} />);
        await waitForEditor();

        expect(screen.getByText("Saving…")).toBeInTheDocument();
        expect(saveButton()).toBeDisabled();
        expect(screen.getByRole("button", { name: "Text" })).toBeDisabled();
        fireEvent.click(listItem("nome"));
        expect(nameInput()).toBeDisabled();
        expect(screen.getByLabelText("Type")).toBeDisabled();
        expect(screen.getByRole("button", { name: "Delete field" })).toBeDisabled();

        const before = fieldBox("nome").style.left;
        focusField("nome");
        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowRight" });
        expect(fieldBox("nome").style.left).toBe(before);
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "t" });
        expect(screen.getByRole("button", { name: "Text" })).toHaveAttribute(
            "aria-pressed",
            "false",
        );
    });

    it("keeps typed values on conflict and offers Reload", async () => {
        const onReload = vi.fn();
        const onSave = vi.fn();
        render(
            <FieldsEditor
                {...baseProps({ onSave, saveState: "conflict", onReload })}
            />,
        );
        await waitForEditor();

        fireEvent.click(listItem("nome"));
        fireEvent.change(nameInput(), { target: { value: "Client" } });
        expect(screen.getByText("Someone else changed these fields.")).toBeInTheDocument();
        expect(nameInput()).toHaveValue("Client");
        expect(saveButton()).toBeDisabled();
        fireEvent.click(screen.getByRole("button", { name: "Reload" }));
        expect(onReload).toHaveBeenCalledTimes(1);
        expect(onSave).not.toHaveBeenCalled();
    });

    it("shows a network error with Try again and keeps the fields", async () => {
        const onRetry = vi.fn();
        render(
            <FieldsEditor
                {...baseProps({ saveState: "error", onRetry, saveError: "Connection reset." })}
            />,
        );
        await waitForEditor();

        expect(screen.getByText("Could not save the fields")).toBeInTheDocument();
        expect(screen.getByText("Connection reset.")).toBeInTheDocument();
        expect(fieldBoxes()).toHaveLength(3);
        fireEvent.click(screen.getByRole("button", { name: "Try again" }));
        expect(onRetry).toHaveBeenCalledTimes(1);
    });

    it("shows the default network error message", async () => {
        render(<FieldsEditor {...baseProps({ saveState: "error" })} />);
        await waitForEditor();
        expect(
            screen.getByText("The connection failed. Nothing was lost; try again."),
        ).toBeInTheDocument();
    });

    it("explains unsupported PDFs in plain language", async () => {
        const { rerender } = render(
            <FieldsEditor
                {...baseProps({ unsupportedReason: "encrypted", source: undefined })}
            />,
        );
        await screen.findByRole("dialog", { name: "Variable data" });
        expect(
            screen.getByText("This PDF is password-protected. Upload a version without a password."),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Text" })).toBeNull();

        rerender(
            <FieldsEditor
                {...baseProps({ unsupportedReason: "too_many_pages", source: undefined })}
            />,
        );
        expect(
            screen.getByText("This PDF has too many pages. The limit is 200 pages."),
        ).toBeInTheDocument();
    });

    it("shows an unsupported message when the PDF loader fails", async () => {
        vi.mocked(loadPdfDocument).mockRejectedValue(
            new PdfLoadError("encrypted", "password"),
        );
        render(<FieldsEditor {...baseProps()} />);
        await screen.findByRole("dialog", { name: "Variable data" });
        expect(
            await screen.findByText(
                "This PDF is password-protected. Upload a version without a password.",
            ),
        ).toBeInTheDocument();
    });

    it("handles Escape in levels: drawing, selection, then close", async () => {
        const onClose = vi.fn();
        render(<FieldsEditor {...baseProps({ onClose })} />);
        await waitForEditor();

        focusField("nome");
        fireEvent.click(screen.getByRole("button", { name: "Text" }));
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
        expect(screen.getByRole("button", { name: "Select" })).toHaveAttribute(
            "aria-pressed",
            "true",
        );
        expect(fieldBox("nome")).toHaveAttribute("aria-pressed", "true");

        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
        expect(fieldBox("nome")).toHaveAttribute("aria-pressed", "false");
        expect(screen.getByText("No field selected.")).toBeInTheDocument();
        expect(onClose).not.toHaveBeenCalled();

        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("closes directly when there are no unsaved changes", async () => {
        const onClose = vi.fn();
        render(<FieldsEditor {...baseProps({ onClose })} />);
        await waitForEditor();

        const dialog = screen.getByRole("dialog", { name: "Variable data" });
        fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
        expect(onClose).toHaveBeenCalledTimes(1);
        expect(screen.queryByRole("dialog", { name: "Discard changes?" })).toBeNull();
    });

    it("asks before discarding changes when closing", async () => {
        const onClose = vi.fn();
        render(<FieldsEditor {...baseProps({ onClose })} />);
        await waitForEditor();

        const dialog = screen.getByRole("dialog", { name: "Variable data" });
        fireEvent.click(listItem("nome"));
        fireEvent.change(nameInput(), { target: { value: "Client" } });
        fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));

        const confirm = await screen.findByRole("dialog", { name: "Discard changes?" });
        expect(onClose).not.toHaveBeenCalled();
        fireEvent.click(within(confirm).getByRole("button", { name: "Keep editing" }));
        expect(screen.queryByRole("dialog", { name: "Discard changes?" })).toBeNull();
        expect(nameInput()).toHaveValue("Client");

        fireEvent.click(within(dialog).getByRole("button", { name: "Close" }));
        const again = await screen.findByRole("dialog", { name: "Discard changes?" });
        fireEvent.click(within(again).getByRole("button", { name: "Discard" }));
        expect(onClose).toHaveBeenCalledTimes(1);
    });

    it("announces and shows used-by warning and saved toast", async () => {
        const usedBy = [{ flow_id: "flow_1", name: "Proposal" }];
        const { rerender } = render(
            <FieldsEditor {...baseProps({ usedBy, saveState: "idle" })} />,
        );
        await waitForEditor();
        expect(
            screen.getByText("Used in 1 flow. Publish it again to apply the change."),
        ).toBeInTheDocument();
        expect(screen.queryByText("Unsaved changes")).toBeNull();

        rerender(<FieldsEditor {...baseProps({ usedBy, saveState: "saved" })} />);
        expect(await screen.findByText("Variable data saved")).toBeInTheDocument();
        expect(
            screen.getByText("Variable data saved").closest(".sofa-toast"),
        ).not.toBeNull();
    });

    it("warns when the signed PDF will be filled", async () => {
        render(<FieldsEditor {...baseProps({ signed: true })} />);
        await waitForEditor();
        expect(
            screen.getByText(
                "This PDF has a digital signature. Filling the fields invalidates the signature.",
            ),
        ).toBeInTheDocument();
    });

    it("derives keys from the final names on the first save and keeps them afterwards", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave, initialFields: [] })} />);
        await waitForPages();

        fireEvent.click(screen.getByRole("button", { name: "Add text field" }));
        await waitFor(() => expect(fieldBoxes()).toHaveLength(1));
        expect(nameInput()).toHaveFocus();
        fireEvent.change(nameInput(), { target: { value: "Nome" } });

        nameInput().blur();
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "t" });
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });
        await waitFor(() => expect(fieldBoxes()).toHaveLength(2));
        expect(nameInput()).toHaveFocus();
        fireEvent.change(nameInput(), { target: { value: "Data" } });

        nameInput().blur();
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "t" });
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Enter" });
        await waitFor(() => expect(fieldBoxes()).toHaveLength(3));
        expect(nameInput()).toHaveFocus();
        fireEvent.change(nameInput(), { target: { value: "Aceite" } });

        let saved = savePayload(onSave).fields;
        expect(saved.map((field) => [field.key, field.label])).toEqual([
            ["nome", "Nome"],
            ["data", "Data"],
            ["aceite", "Aceite"],
        ]);

        fireEvent.click(listItem("nome"));
        fireEvent.change(nameInput(), { target: { value: "Cliente" } });
        saved = savePayload(onSave).fields;
        expect(saved.find((field) => field.label === "Cliente")).toMatchObject({
            key: "nome",
            label: "Cliente",
        });
    });

    it("keeps the saved key of a persisted field when it is renamed", async () => {
        const onSave = vi.fn();
        render(
            <FieldsEditor
                {...baseProps({
                    onSave,
                    initialFields: [
                        {
                            key: "campo_1",
                            label: "Nome",
                            type: "text",
                            page: 1,
                            x: 0.1,
                            y: 0.1,
                            w: 0.3,
                            h: 0.05,
                        },
                    ],
                })}
            />,
        );
        await waitForEditor();

        fireEvent.click(listItem("campo_1"));
        fireEvent.change(nameInput(), { target: { value: "Cliente" } });
        const saved = savePayload(onSave).fields;
        expect(saved).toHaveLength(1);
        expect(saved[0]).toMatchObject({ key: "campo_1", label: "Cliente" });
    });

    it("keeps undo, redo, selection and name focus while deriving keys", async () => {
        const onSave = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave, initialFields: [] })} />);
        await waitForPages();

        fireEvent.click(screen.getByRole("button", { name: "Add text field" }));
        await waitFor(() => expect(fieldBoxes()).toHaveLength(1));
        expect(nameInput()).toHaveFocus();
        fireEvent.change(nameInput(), { target: { value: "Nome" } });

        fireEvent.click(screen.getByRole("button", { name: "Undo" }));
        expect(nameInput()).toHaveValue("Field 1");
        fireEvent.click(screen.getByRole("button", { name: "Redo" }));
        expect(nameInput()).toHaveValue("Nome");

        const saved = savePayload(onSave).fields;
        expect(byKey(saved, "nome")).toMatchObject({ key: "nome", label: "Nome" });
        expect(listItem("nome")).toHaveAttribute("aria-pressed", "true");
        expect(nameInput()).toHaveFocus();
    });

    it("previews the current unsaved fields without saving", async () => {
        const onSave = vi.fn();
        const onPreview = vi.fn();
        render(<FieldsEditor {...baseProps({ onSave, onPreview })} />);
        await waitForEditor();

        fireEvent.click(listItem("nome"));
        fireEvent.change(nameInput(), { target: { value: "Client" } });
        fireEvent.keyDown(fieldBox("nome"), { key: "ArrowRight" });
        fireEvent.click(screen.getByRole("button", { name: "Preview" }));

        expect(onPreview).toHaveBeenCalledTimes(1);
        const previewed = byKey(onPreview.mock.calls[0]?.[0] as DocumentField[], "nome");
        expect(previewed.label).toBe("Client");
        expect(previewed.x).toBeCloseTo(0.1 + 1 / 600, 6);
        expect(onSave).not.toHaveBeenCalled();
    });

    it("derives the preview key from the current name of a new field", async () => {
        const onPreview = vi.fn();
        render(
            <FieldsEditor
                {...baseProps({ onPreview, initialFields: [] })}
            />,
        );
        await waitForPages();

        fireEvent.click(screen.getByRole("button", { name: "Add text field" }));
        await waitFor(() => expect(fieldBoxes()).toHaveLength(1));
        expect(nameInput()).toHaveFocus();
        fireEvent.change(nameInput(), { target: { value: "Nome" } });
        fireEvent.click(screen.getByRole("button", { name: "Preview" }));

        const previewed = onPreview.mock.calls[0]?.[0] as DocumentField[];
        expect(previewed).toHaveLength(1);
        expect(previewed[0]).toMatchObject({ key: "nome", label: "Nome" });
    });

    it("renders the Portuguese catalogue texts", async () => {
        forceLocale("pt-BR");
        render(<FieldsEditor {...baseProps({ initialFields: [] })} />);
        await waitForPages();
        expect(
            screen.getByRole("dialog", { name: translate("documentFields.title") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("documentFields.save") }),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("documentFields.emptyInvite")),
        ).toBeInTheDocument();
    });
});
