import { describe, expect, it } from "vitest";
import {
    MAX_FIELDS,
    MAX_HISTORY,
    MAX_LABEL_LENGTH,
    MIN_FIELD_SIZE,
    createFieldsState,
    fieldByKey,
    fieldKeyFromLabel,
    fieldRect,
    fieldsReducer,
    isValidFieldKey,
    labelError,
    pageSizeFor,
    prepareFieldsForSave,
    type DocumentField,
    type FieldsAction,
    type FieldsState,
    type PageInfo,
} from "./fieldState";

const PAGES: PageInfo[] = [
    { number: 1, width: 600, height: 800 },
    { number: 2, width: 800, height: 600 },
];

function apply(state: FieldsState, action: FieldsAction): FieldsState {
    return fieldsReducer(state, action);
}

function withField(
    state: FieldsState,
    label: string,
    overrides: Partial<Omit<DocumentField, "label">> = {},
): FieldsState {
    const field = apply(state, {
        type: "create",
        field: {
            label,
            type: overrides.type ?? "text",
            page: overrides.page ?? 1,
            rect: {
                x: overrides.x ?? 0.1,
                y: overrides.y ?? 0.2,
                w: overrides.w ?? 0.3,
                h: overrides.h ?? 0.1,
            },
        },
    });
    return field;
}

function onlyField(state: FieldsState): DocumentField {
    expect(state.fields).toHaveLength(1);
    return state.fields[0]!;
}

function expectRectClose(rect: ReturnType<typeof fieldRect>, expected: ReturnType<typeof fieldRect>) {
    expect(rect.x).toBeCloseTo(expected.x, 9);
    expect(rect.y).toBeCloseTo(expected.y, 9);
    expect(rect.w).toBeCloseTo(expected.w, 9);
    expect(rect.h).toBeCloseTo(expected.h, 9);
}

describe("field keys", () => {
    it("derives stable keys from the label", () => {
        expect(fieldKeyFromLabel("Full Name")).toBe("full_name");
        expect(fieldKeyFromLabel("  Total 2026! ")).toBe("total_2026");
        expect(fieldKeyFromLabel("Cr\u00e8me Br\u00fbl\u00e9e")).toBe("creme_brulee");
        expect(fieldKeyFromLabel("2026 Total")).toBe("field_2026_total");
        expect(fieldKeyFromLabel("***")).toBe("field");
        expect(isValidFieldKey(fieldKeyFromLabel("Full Name"))).toBe(true);
        expect(isValidFieldKey("field_2026_total")).toBe(true);
        expect(isValidFieldKey("1invalid")).toBe(false);
        expect(isValidFieldKey("Upper")).toBe(false);
    });

    it("suffixes a colliding key", () => {
        expect(fieldKeyFromLabel("Full Name", ["full_name"])).toBe("full_name_2");
        expect(fieldKeyFromLabel("Full Name", ["full_name", "full_name_2"])).toBe("full_name_3");
        expect(fieldKeyFromLabel("Full Name", ["other"])).toBe("full_name");
    });

    it("generates a unique key when a previous field kept the old key", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const firstKey = onlyField(state).key;
        state = apply(state, { type: "rename", key: firstKey, label: "Client Name" });
        state = withField(state, "Full Name");
        expect(state.fields.map((field) => field.key)).toEqual(["full_name", "full_name_2"]);
    });

    it("derives keys from the final names on first persist and keeps persisted keys", () => {
        const persisted: DocumentField = {
            key: "campo_1",
            label: "Nome",
            type: "text",
            page: 1,
            x: 0.1,
            y: 0.2,
            w: 0.3,
            h: 0.1,
        };
        const created = withField(createFieldsState(PAGES, [persisted]), "Field 1");
        let state = apply(created, {
            type: "rename",
            key: "field_1",
            label: "Nome do cliente",
        });
        const second = withField(state, "Field 2");
        state = apply(second, { type: "rename", key: "field_2", label: "Data" });
        const third = withField(state, "Field 3");
        state = apply(third, { type: "rename", key: "field_3", label: "Aceite" });

        const prepared = prepareFieldsForSave(state.fields, state.persistedKeys);
        expect(prepared.fields.map((field) => [field.key, field.label])).toEqual([
            ["campo_1", "Nome"],
            ["nome_do_cliente", "Nome do cliente"],
            ["data", "Data"],
            ["aceite", "Aceite"],
        ]);
        expect(prepared.mapping).toEqual({
            ["campo_1"]: "campo_1",
            field_1: "nome_do_cliente",
            field_2: "data",
            field_3: "aceite",
        });

        state = apply(state, { type: "persist", mapping: prepared.mapping });
        expect(state.fields.map((field) => field.key)).toEqual([
            "campo_1",
            "nome_do_cliente",
            "data",
            "aceite",
        ]);
        expect(state.persistedKeys).toEqual(
            expect.arrayContaining(["campo_1", "nome_do_cliente", "data", "aceite"]),
        );

        const renamed = apply(state, {
            type: "rename",
            key: "nome_do_cliente",
            label: "Cliente",
        });
        const again = prepareFieldsForSave(renamed.fields, renamed.persistedKeys);
        expect(again.fields.find((field) => field.label === "Cliente")?.key).toBe(
            "nome_do_cliente",
        );
        expect(again.mapping["campo_1"]).toBe("campo_1");
    });

    it("suffixes a new key colliding with a persisted key", () => {
        const persisted: DocumentField = {
            key: "nome",
            label: "Client name",
            type: "text",
            page: 1,
            x: 0.1,
            y: 0.2,
            w: 0.3,
            h: 0.1,
        };
        let state = createFieldsState(PAGES, [persisted]);
        state = apply(state, {
            type: "create",
            field: {
                label: "Nome",
                type: "text",
                page: 1,
                rect: { x: 0.1, y: 0.4, w: 0.3, h: 0.1 },
            },
        });
        const prepared = prepareFieldsForSave(state.fields, state.persistedKeys);
        expect(prepared.fields.map((field) => field.key)).toEqual(["nome", "nome_2"]);
    });

    it("keeps selection and history coherent after keys are persisted", () => {
        let state = withField(createFieldsState(PAGES), "Field 1");
        state = apply(state, { type: "rename", key: "field_1", label: "Nome" });
        state = apply(state, { type: "move", key: "field_1", x: 0.4, y: 0.5 });
        const prepared = prepareFieldsForSave(state.fields, state.persistedKeys);
        state = apply(state, { type: "persist", mapping: prepared.mapping });

        expect(state.selectedKey).toBe("nome");
        expect(state.fields[0]?.key).toBe("nome");
        state = apply(state, { type: "undo" });
        expect(state.selectedKey).toBe("nome");
        expect(state.fields[0]?.key).toBe("nome");
        expect(state.fields[0]?.label).toBe("Nome");
        expectRectClose(fieldRect(state.fields[0]!), { x: 0.1, y: 0.2, w: 0.3, h: 0.1 });
        state = apply(state, { type: "redo" });
        expect(state.selectedKey).toBe("nome");
        expectRectClose(fieldRect(state.fields[0]!), { x: 0.4, y: 0.5, w: 0.3, h: 0.1 });
    });
});

describe("label validation", () => {
    it("checks empty, length and duplicate names ignoring case", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const field = onlyField(state);
        expect(labelError(state.fields, "")).toBe("empty");
        expect(labelError(state.fields, "   ")).toBe("empty");
        expect(labelError(state.fields, "a".repeat(MAX_LABEL_LENGTH + 1))).toBe("too_long");
        expect(labelError(state.fields, "a".repeat(MAX_LABEL_LENGTH))).toBeNull();
        expect(labelError(state.fields, "full name")).toBe("duplicate");
        expect(labelError(state.fields, "FULL NAME")).toBe("duplicate");
        expect(labelError(state.fields, "full name", field.key)).toBeNull();
        expect(labelError(state.fields, "Other")).toBeNull();
    });

    it("finds pages and fields by lookup", () => {
        const state = withField(createFieldsState(PAGES), "Full Name");
        const field = onlyField(state);
        expect(pageSizeFor(PAGES, 2)).toEqual({ number: 2, width: 800, height: 600 });
        expect(pageSizeFor(PAGES, 3)).toBeNull();
        expect(fieldByKey(state.fields, field.key)).toEqual(field);
        expect(fieldByKey(state.fields, "missing")).toBeNull();
    });
});

describe("create", () => {
    it("creates a field, trims the label and selects it", () => {
        const initial = createFieldsState(PAGES);
        const state = apply(initial, {
            type: "create",
            field: {
                label: "  Full Name  ",
                type: "text",
                page: 1,
                rect: { x: 0.1, y: 0.2, w: 0.3, h: 0.1 },
            },
        });
        expect(state.fields).toEqual([
            {
                key: "full_name",
                label: "Full Name",
                type: "text",
                page: 1,
                x: 0.1,
                y: 0.2,
                w: 0.3,
                h: 0.1,
            },
        ]);
        expect(state.selectedKey).toBe("full_name");
        expect(state.past).toHaveLength(1);
        expect(state.future).toHaveLength(0);
        expect(initial.fields).toHaveLength(0);
    });

    it("applies the minimum area and keeps the field on the page", () => {
        let state = createFieldsState(PAGES);
        state = apply(state, {
            type: "create",
            field: {
                label: "Tiny Text",
                type: "text",
                page: 1,
                rect: { x: 0.98, y: 0.98, w: 0.001, h: 0.001 },
            },
        });
        let field = onlyField(state);
        expect(field.w).toBeCloseTo(MIN_FIELD_SIZE.text.width / 600, 9);
        expect(field.h).toBeCloseTo(MIN_FIELD_SIZE.text.height / 800, 9);
        expect(field.x + field.w).toBeLessThanOrEqual(1);
        expect(field.y + field.h).toBeLessThanOrEqual(1);

        state = createFieldsState(PAGES);
        state = apply(state, {
            type: "create",
            field: {
                label: "Tiny Mark",
                type: "boolean",
                page: 2,
                rect: { x: 0.5, y: 0.5, w: 0.001, h: 0.001 },
            },
        });
        field = onlyField(state);
        expect(field.type).toBe("boolean");
        expect(field.w).toBeCloseTo(MIN_FIELD_SIZE.boolean.width / 800, 9);
        expect(field.h).toBeCloseTo(MIN_FIELD_SIZE.boolean.height / 600, 9);
    });

    it("rejects invalid names, pages and the field limit", () => {
        const empty = createFieldsState(PAGES);
        expect(
            apply(empty, {
                type: "create",
                field: {
                    label: "   ",
                    type: "text",
                    page: 1,
                    rect: { x: 0.1, y: 0.1, w: 0.2, h: 0.1 },
                },
            }),
        ).toBe(empty);
        expect(
            apply(empty, {
                type: "create",
                field: {
                    label: "Missing Page",
                    type: "text",
                    page: 9,
                    rect: { x: 0.1, y: 0.1, w: 0.2, h: 0.1 },
                },
            }),
        ).toBe(empty);

        let full = createFieldsState(PAGES);
        for (let index = 0; index < MAX_FIELDS; index += 1) {
            full = apply(full, {
                type: "create",
                field: {
                    label: `Field ${index}`,
                    type: "text",
                    page: 1,
                    rect: { x: 0.01, y: 0.01, w: 0.05, h: 0.05 },
                },
            });
        }
        expect(full.fields).toHaveLength(MAX_FIELDS);
        const overflow = apply(full, {
            type: "create",
            field: {
                label: "One Too Many",
                type: "text",
                page: 1,
                rect: { x: 0.1, y: 0.1, w: 0.1, h: 0.1 },
            },
        });
        expect(overflow).toBe(full);
    });

    it("rejects a duplicate name ignoring case", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const before = state;
        state = apply(state, {
            type: "create",
            field: {
                label: "full name",
                type: "boolean",
                page: 1,
                rect: { x: 0.4, y: 0.4, w: 0.2, h: 0.1 },
            },
        });
        expect(state).toBe(before);
    });
});

describe("move", () => {
    it("moves a field within the page keeping its size", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const initial = onlyField(state);
        state = apply(state, { type: "move", key: initial.key, x: 0.4, y: 0.6 });
        expectRectClose(fieldRect(onlyField(state)), { x: 0.4, y: 0.6, w: 0.3, h: 0.1 });
        expect(state.past).toHaveLength(2);
    });

    it("does not let the field leave the page", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "move", key, x: 5, y: 5 });
        let field = onlyField(state);
        expect(field.x).toBeCloseTo(0.7, 9);
        expect(field.y).toBeCloseTo(0.9, 9);
        state = apply(state, { type: "move", key, x: -2, y: -3 });
        field = onlyField(state);
        expect(field.x).toBe(0);
        expect(field.y).toBe(0);
    });

    it("ignores unknown fields and unchanged positions", () => {
        const state = withField(createFieldsState(PAGES), "Full Name");
        expect(apply(state, { type: "move", key: "missing", x: 0.5, y: 0.5 })).toBe(state);
        const field = onlyField(state);
        expect(apply(state, { type: "move", key: field.key, x: field.x, y: field.y })).toBe(
            state,
        );
    });
});

describe("resize", () => {
    it("applies a rectangle with the minimum area", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "resize", key, rect: { x: 0.1, y: 0.2, w: 0.4, h: 0.2 } });
        expectRectClose(fieldRect(onlyField(state)), { x: 0.1, y: 0.2, w: 0.4, h: 0.2 });
        state = apply(state, { type: "resize", key, rect: { x: 0.1, y: 0.2, w: 0.001, h: 0.001 } });
        const field = onlyField(state);
        expect(field.w).toBeCloseTo(MIN_FIELD_SIZE.text.width / 600, 9);
        expect(field.h).toBeCloseTo(MIN_FIELD_SIZE.text.height / 800, 9);
    });

    it("resizes with a handle and respects the page border", () => {
        let state = withField(createFieldsState(PAGES), "Full Name", {
            x: 0.2,
            y: 0.3,
            w: 0.3,
            h: 0.2,
        });
        const key = onlyField(state).key;
        state = apply(state, {
            type: "resizeHandle",
            key,
            handle: "se",
            pointer: { x: 0.7, y: 0.8 },
        });
        expectRectClose(fieldRect(onlyField(state)), { x: 0.2, y: 0.3, w: 0.5, h: 0.5 });
        state = apply(state, {
            type: "resizeHandle",
            key,
            handle: "nw",
            pointer: { x: 0.05, y: 0.1 },
        });
        expectRectClose(fieldRect(onlyField(state)), { x: 0.05, y: 0.1, w: 0.65, h: 0.7 });
        state = apply(state, {
            type: "resizeHandle",
            key,
            handle: "e",
            pointer: { x: 1.4, y: 0.5 },
        });
        let field = onlyField(state);
        expect(field.x + field.w).toBeCloseTo(1, 9);
        state = apply(state, {
            type: "resizeHandle",
            key,
            handle: "e",
            pointer: { x: 0, y: 0.5 },
        });
        field = onlyField(state);
        expect(field.w).toBeCloseTo(MIN_FIELD_SIZE.text.width / 600, 9);
    });

    it("ignores unknown keys and unchanged rectangles", () => {
        const state = withField(createFieldsState(PAGES), "Full Name");
        const field = onlyField(state);
        expect(
            apply(state, { type: "resize", key: "missing", rect: { x: 0, y: 0, w: 0.2, h: 0.2 } }),
        ).toBe(state);
        expect(apply(state, { type: "resize", key: field.key, rect: fieldRect(field) })).toBe(
            state,
        );
        expect(
            apply(state, {
                type: "resizeHandle",
                key: "missing",
                handle: "e",
                pointer: { x: 0.5, y: 0.5 },
            }),
        ).toBe(state);
    });
});

describe("rename", () => {
    it("changes the name and keeps the key", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "rename", key, label: "  Client Name  " });
        expect(onlyField(state)).toEqual({
            ...onlyField(state),
            key,
            label: "Client Name",
        });
        expect(onlyField(state).key).toBe("full_name");
    });

    it("rejects empty, duplicate and oversized names", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        state = withField(state, "Agreement");
        const key = state.fields[0]!.key;
        const before = state;
        expect(apply(state, { type: "rename", key, label: "   " })).toBe(before);
        expect(apply(state, { type: "rename", key, label: "agreement" })).toBe(before);
        expect(
            apply(state, { type: "rename", key, label: "a".repeat(MAX_LABEL_LENGTH + 1) }),
        ).toBe(before);
        expect(apply(state, { type: "rename", key: "missing", label: "Other" })).toBe(before);
    });

    it("allows changing the case of its own name", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "rename", key, label: "FULL NAME" });
        expect(onlyField(state).label).toBe("FULL NAME");
        expect(onlyField(state).key).toBe(key);
    });

    it("does not record a history entry when the name is unchanged", () => {
        const state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        expect(apply(state, { type: "rename", key, label: "Full Name" })).toBe(state);
        expect(apply(state, { type: "rename", key, label: "  Full Name  " })).toBe(state);
    });
});

describe("change type", () => {
    it("grows a boolean into the minimum text area and keeps the key", () => {
        let state = createFieldsState(PAGES);
        state = apply(state, {
            type: "create",
            field: {
                label: "Agreement",
                type: "boolean",
                page: 1,
                rect: { x: 0.2, y: 0.2, w: 0.01, h: 0.005 },
            },
        });
        const key = onlyField(state).key;
        state = apply(state, { type: "changeType", key, fieldType: "text" });
        const field = onlyField(state);
        expect(field.type).toBe("text");
        expect(field.key).toBe(key);
        expect(field.label).toBe("Agreement");
        expect(field.w).toBeCloseTo(MIN_FIELD_SIZE.text.width / 600, 9);
        expect(field.h).toBeCloseTo(MIN_FIELD_SIZE.text.height / 800, 9);
    });

    it("keeps a larger area when changing to boolean", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "changeType", key, fieldType: "boolean" });
        const field = onlyField(state);
        expect(field.type).toBe("boolean");
        expect(field.w).toBe(0.3);
        expect(field.h).toBe(0.1);
        expect(field.key).toBe(key);
    });

    it("ignores a repeated type and unknown fields", () => {
        const state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        expect(apply(state, { type: "changeType", key, fieldType: "text" })).toBe(state);
        expect(apply(state, { type: "changeType", key: "missing", fieldType: "boolean" })).toBe(
            state,
        );
    });
});

describe("delete", () => {
    it("removes the field and clears its selection", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "delete", key });
        expect(state.fields).toEqual([]);
        expect(state.selectedKey).toBeNull();
        expect(state.past).toHaveLength(2);
    });

    it("keeps the selection of another field and ignores unknown keys", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        state = withField(state, "Agreement");
        const [first, second] = state.fields;
        expect(first && second).toBeTruthy();
        state = apply(state, { type: "select", key: first!.key });
        state = apply(state, { type: "delete", key: second!.key });
        expect(state.selectedKey).toBe(first!.key);
        expect(state.fields.map((field) => field.key)).toEqual([first!.key]);
        const before = state;
        expect(apply(state, { type: "delete", key: "missing" })).toBe(before);
    });
});

describe("undo and redo", () => {
    it("walks back and forward through every edit", () => {
        let state = createFieldsState(PAGES);
        state = withField(state, "Full Name");
        state = withField(state, "Agreement", { type: "boolean", page: 2 });
        const key = state.fields[0]!.key;
        state = apply(state, { type: "move", key, x: 0.4, y: 0.5 });
        state = apply(state, { type: "resize", key, rect: { x: 0.4, y: 0.5, w: 0.2, h: 0.2 } });
        state = apply(state, { type: "rename", key, label: "Client Name" });
        state = apply(state, { type: "changeType", key, fieldType: "boolean" });
        state = apply(state, { type: "delete", key: "agreement" });

        state = apply(state, { type: "undo" });
        expect(state.fields.map((field) => field.label)).toEqual(["Client Name", "Agreement"]);
        expect(state.fields[0]!.type).toBe("boolean");
        state = apply(state, { type: "undo" });
        expect(state.fields[0]!.type).toBe("text");
        expect(state.fields[0]!.label).toBe("Client Name");
        state = apply(state, { type: "undo" });
        expectRectClose(fieldRect(state.fields[0]!), { x: 0.4, y: 0.5, w: 0.2, h: 0.2 });
        state = apply(state, { type: "undo" });
        expectRectClose(fieldRect(state.fields[0]!), { x: 0.4, y: 0.5, w: 0.3, h: 0.1 });
        state = apply(state, { type: "undo" });
        expect(state.fields.map((field) => field.label)).toEqual(["Full Name", "Agreement"]);
        state = apply(state, { type: "undo" });
        expect(state.fields.map((field) => field.label)).toEqual(["Full Name"]);
        state = apply(state, { type: "undo" });
        expect(state.fields).toEqual([]);
        const empty = apply(state, { type: "undo" });
        expect(empty).toBe(state);

        state = apply(state, { type: "redo" });
        expect(state.fields.map((field) => field.label)).toEqual(["Full Name"]);
        state = apply(state, { type: "redo" });
        expect(state.fields.map((field) => field.label)).toEqual(["Full Name", "Agreement"]);
        state = apply(state, { type: "redo" });
        expectRectClose(fieldRect(state.fields[0]!), { x: 0.4, y: 0.5, w: 0.3, h: 0.1 });
        state = apply(state, { type: "redo" });
        expectRectClose(fieldRect(state.fields[0]!), { x: 0.4, y: 0.5, w: 0.2, h: 0.2 });
        state = apply(state, { type: "redo" });
        expect(state.fields[0]!.label).toBe("Client Name");
        state = apply(state, { type: "redo" });
        expect(state.fields[0]!.type).toBe("boolean");
        state = apply(state, { type: "redo" });
        expect(state.fields).toHaveLength(1);
        expect(state.fields[0]!.label).toBe("Client Name");
        const end = apply(state, { type: "redo" });
        expect(end).toBe(state);
    });

    it("drops the redo stack after a new edit", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "move", key, x: 0.4, y: 0.5 });
        state = apply(state, { type: "undo" });
        expect(state.future).toHaveLength(1);
        state = apply(state, { type: "move", key, x: 0.5, y: 0.6 });
        expect(state.future).toHaveLength(0);
        expect(apply(state, { type: "redo" })).toBe(state);
    });

    it("does not record selection changes and clears vanished selections", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        state = apply(state, { type: "select", key: null });
        expect(state.selectedKey).toBeNull();
        state = apply(state, { type: "select", key: "missing" });
        expect(state.selectedKey).toBeNull();
        state = apply(state, { type: "undo" });
        expect(state.fields).toEqual([]);
        expect(state.selectedKey).toBeNull();
        state = apply(state, { type: "redo" });
        expect(state.selectedKey).toBeNull();
        state = apply(state, { type: "select", key });
        expect(state.selectedKey).toBe(key);
        state = apply(state, { type: "undo" });
        expect(state.selectedKey).toBeNull();
    });

    it("limits the history size", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const key = onlyField(state).key;
        for (let index = 0; index < MAX_HISTORY + 5; index += 1) {
            state = apply(state, {
                type: "move",
                key,
                x: (index % 10) / 20,
                y: ((index + 1) % 10) / 20,
            });
        }
        expect(state.past).toHaveLength(MAX_HISTORY);
        let steps = 0;
        while (state.past.length > 0) {
            state = apply(state, { type: "undo" });
            steps += 1;
        }
        expect(steps).toBe(MAX_HISTORY);
        expect(apply(state, { type: "undo" })).toBe(state);
    });
});

describe("load", () => {
    it("replaces the document and resets history and selection", () => {
        let state = withField(createFieldsState(PAGES), "Full Name");
        const existing = state.fields;
        state = apply(state, { type: "move", key: existing[0]!.key, x: 0.3, y: 0.4 });
        const loaded = apply(state, {
            type: "load",
            pages: [{ number: 1, width: 595, height: 842 }],
            fields: existing,
        });
        expect(loaded.pages).toEqual([{ number: 1, width: 595, height: 842 }]);
        expect(loaded.fields).toEqual(existing);
        expect(loaded.selectedKey).toBeNull();
        expect(loaded.past).toEqual([]);
        expect(loaded.future).toEqual([]);
    });
});
