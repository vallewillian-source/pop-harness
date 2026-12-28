import {
  clampFractionRect,
  resizeFractionRect,
  type FractionRect,
  type Point,
  type ResizeHandle,
  type Size,
} from "./geometry";

export type FieldType = "text" | "boolean";

export type DocumentField = {
  key: string;
  label: string;
  type: FieldType;
  page: number;
  x: number;
  y: number;
  w: number;
  h: number;
};

export type PageInfo = {
  number: number;
  width: number;
  height: number;
};

export type FieldLabelError = "empty" | "too_long" | "duplicate";

export type FieldsState = {
  pages: PageInfo[];
  fields: DocumentField[];
  selectedKey: string | null;
  past: DocumentField[][];
  future: DocumentField[][];
};

export type CreateFieldInput = {
  label: string;
  type: FieldType;
  page: number;
  rect: FractionRect;
};

export type FieldsAction =
  | { type: "load"; pages: PageInfo[]; fields: DocumentField[] }
  | { type: "create"; field: CreateFieldInput }
  | { type: "select"; key: string | null }
  | { type: "move"; key: string; x: number; y: number }
  | { type: "resize"; key: string; rect: FractionRect }
  | { type: "resizeHandle"; key: string; handle: ResizeHandle; pointer: Point }
  | { type: "rename"; key: string; label: string }
  | { type: "changeType"; key: string; fieldType: FieldType }
  | { type: "delete"; key: string }
  | { type: "undo" }
  | { type: "redo" };

export const MAX_FIELDS = 100;
export const MAX_LABEL_LENGTH = 80;
export const MAX_HISTORY = 100;

export const MIN_FIELD_SIZE: Record<FieldType, Size> = {
  text: { width: 12, height: 10 },
  boolean: { width: 8, height: 8 },
};

export function minSizeForType(type: FieldType): Size {
  return MIN_FIELD_SIZE[type];
}

export function isValidFieldKey(key: string): boolean {
  return /^[a-z][a-z0-9_]*$/.test(key);
}

function slugFromLabel(label: string): string {
  const folded = label
    .normalize("NFD")
    .replace(/[\u0300-\u036f]/g, "")
    .toLowerCase();
  const slug = folded.replace(/[^a-z0-9]+/g, "_").replace(/^_+|_+$/g, "");
  if (slug.length === 0) return "field";
  if (!/^[a-z]/.test(slug)) return `field_${slug}`;
  return slug;
}

export function fieldKeyFromLabel(label: string, existingKeys: Iterable<string> = []): string {
  const base = slugFromLabel(label);
  const taken = new Set(existingKeys);
  if (!taken.has(base)) return base;
  let suffix = 2;
  let candidate = `${base}_${suffix}`;
  while (taken.has(candidate)) {
    suffix += 1;
    candidate = `${base}_${suffix}`;
  }
  return candidate;
}

export function labelError(
  fields: readonly DocumentField[],
  label: string,
  excludeKey: string | null = null,
): FieldLabelError | null {
  const trimmed = label.trim();
  if (trimmed.length === 0) return "empty";
  if (trimmed.length > MAX_LABEL_LENGTH) return "too_long";
  const folded = trimmed.toLowerCase();
  const duplicate = fields.some(
    (field) =>
      field.key !== excludeKey && field.label.trim().toLowerCase() === folded,
  );
  return duplicate ? "duplicate" : null;
}

export function pageSizeFor(pages: readonly PageInfo[], page: number): PageInfo | null {
  return pages.find((item) => item.number === page) ?? null;
}

export function fieldRect(field: DocumentField): FractionRect {
  return { x: field.x, y: field.y, w: field.w, h: field.h };
}

export function fieldByKey(
  fields: readonly DocumentField[],
  key: string,
): DocumentField | null {
  return fields.find((field) => field.key === key) ?? null;
}

export function createFieldsState(
  pages: PageInfo[] = [],
  fields: DocumentField[] = [],
): FieldsState {
  return {
    pages: [...pages],
    fields: [...fields],
    selectedKey: null,
    past: [],
    future: [],
  };
}

function withRect(field: DocumentField, rect: FractionRect): DocumentField {
  return { ...field, x: rect.x, y: rect.y, w: rect.w, h: rect.h };
}

function sameRect(field: DocumentField, rect: FractionRect): boolean {
  return field.x === rect.x && field.y === rect.y && field.w === rect.w && field.h === rect.h;
}

function commit(state: FieldsState, fields: DocumentField[]): FieldsState {
  const past = [...state.past, state.fields].slice(-MAX_HISTORY);
  return { ...state, fields, past, future: [] };
}

function applyLabelUpdate(state: FieldsState, index: number, field: DocumentField, label: string): FieldsState {
  if (label === field.label) return state;
  if (labelError(state.fields, label, field.key) !== null) return state;
  const fields = state.fields.slice();
  fields[index] = { ...field, label };
  return commit(state, fields);
}

export function fieldsReducer(state: FieldsState, action: FieldsAction): FieldsState {
  switch (action.type) {
    case "load":
      return createFieldsState(action.pages, action.fields);
    case "select": {
      if (action.key !== null && fieldByKey(state.fields, action.key) === null) {
        return state.selectedKey === null ? state : { ...state, selectedKey: null };
      }
      return state.selectedKey === action.key ? state : { ...state, selectedKey: action.key };
    }
    case "create": {
      if (state.fields.length >= MAX_FIELDS) return state;
      const pageInfo = pageSizeFor(state.pages, action.field.page);
      if (pageInfo === null) return state;
      const label = action.field.label.trim();
      if (labelError(state.fields, label) !== null) return state;
      const key = fieldKeyFromLabel(
        label,
        state.fields.map((field) => field.key),
      );
      const rect = clampFractionRect(
        action.field.rect,
        MIN_FIELD_SIZE[action.field.type],
        pageInfo,
      );
      const created: DocumentField = {
        key,
        label,
        type: action.field.type,
        page: pageInfo.number,
        x: rect.x,
        y: rect.y,
        w: rect.w,
        h: rect.h,
      };
      const fields = [...state.fields, created];
      const past = [...state.past, state.fields].slice(-MAX_HISTORY);
      return { ...state, fields, selectedKey: key, past, future: [] };
    }
    case "move": {
      const index = state.fields.findIndex((field) => field.key === action.key);
      const field = state.fields[index];
      if (field === undefined) return state;
      const pageInfo = pageSizeFor(state.pages, field.page);
      if (pageInfo === null) return state;
      const rect = clampFractionRect(
        { ...fieldRect(field), x: action.x, y: action.y },
        MIN_FIELD_SIZE[field.type],
        pageInfo,
      );
      if (sameRect(field, rect)) return state;
      const fields = state.fields.slice();
      fields[index] = withRect(field, rect);
      return commit(state, fields);
    }
    case "resize": {
      const index = state.fields.findIndex((field) => field.key === action.key);
      const field = state.fields[index];
      if (field === undefined) return state;
      const pageInfo = pageSizeFor(state.pages, field.page);
      if (pageInfo === null) return state;
      const rect = clampFractionRect(action.rect, MIN_FIELD_SIZE[field.type], pageInfo);
      if (sameRect(field, rect)) return state;
      const fields = state.fields.slice();
      fields[index] = withRect(field, rect);
      return commit(state, fields);
    }
    case "resizeHandle": {
      const index = state.fields.findIndex((field) => field.key === action.key);
      const field = state.fields[index];
      if (field === undefined) return state;
      const pageInfo = pageSizeFor(state.pages, field.page);
      if (pageInfo === null) return state;
      const rect = clampFractionRect(
        resizeFractionRect(
          fieldRect(field),
          action.handle,
          action.pointer,
          MIN_FIELD_SIZE[field.type],
          pageInfo,
        ),
        MIN_FIELD_SIZE[field.type],
        pageInfo,
      );
      if (sameRect(field, rect)) return state;
      const fields = state.fields.slice();
      fields[index] = withRect(field, rect);
      return commit(state, fields);
    }
    case "rename": {
      const index = state.fields.findIndex((field) => field.key === action.key);
      const field = state.fields[index];
      if (field === undefined) return state;
      return applyLabelUpdate(state, index, field, action.label.trim());
    }
    case "changeType": {
      const index = state.fields.findIndex((field) => field.key === action.key);
      const field = state.fields[index];
      if (field === undefined || field.type === action.fieldType) return state;
      const pageInfo = pageSizeFor(state.pages, field.page);
      if (pageInfo === null) return state;
      const rect = clampFractionRect(
        fieldRect(field),
        MIN_FIELD_SIZE[action.fieldType],
        pageInfo,
      );
      const fields = state.fields.slice();
      fields[index] = { ...withRect(field, rect), type: action.fieldType };
      return commit(state, fields);
    }
    case "delete": {
      const index = state.fields.findIndex((field) => field.key === action.key);
      if (index === -1) return state;
      const fields = state.fields.filter((field) => field.key !== action.key);
      const next = commit(state, fields);
      return state.selectedKey === action.key ? { ...next, selectedKey: null } : next;
    }
    case "undo": {
      const previous = state.past[state.past.length - 1];
      if (previous === undefined) return state;
      const past = state.past.slice(0, -1);
      const future = [...state.future, state.fields].slice(-MAX_HISTORY);
      const selectedKey =
        state.selectedKey !== null && previous.some((field) => field.key === state.selectedKey)
          ? state.selectedKey
          : null;
      return { ...state, fields: previous, past, future, selectedKey };
    }
    case "redo": {
      const next = state.future[state.future.length - 1];
      if (next === undefined) return state;
      const future = state.future.slice(0, -1);
      const past = [...state.past, state.fields].slice(-MAX_HISTORY);
      const selectedKey =
        state.selectedKey !== null && next.some((field) => field.key === state.selectedKey)
          ? state.selectedKey
          : null;
      return { ...state, fields: next, past, future, selectedKey };
    }
    default:
      return state;
  }
}
