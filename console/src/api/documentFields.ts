import { ApiError, request, requestBytes, requestFlow } from "./client";
import type { components } from "./schema";
import { translate } from "../i18n";

export type DocumentFieldType = "text" | "boolean";

export type DocumentField = {
    key: string;
    label: string;
    type: DocumentFieldType;
    page: number;
    x: number;
    y: number;
    w: number;
    h: number;
};

export type DocumentPage = {
    number: number;
    width: number;
    height: number;
};

export type DocumentUsage = {
    flow_id: string;
    name: string;
};

export type DocumentFields = {
    version: number;
    status: "ready" | "unsupported";
    reason: string | null;
    signed: boolean;
    pages: DocumentPage[];
    fields: DocumentField[];
    used_by: DocumentUsage[];
};

export type DocumentSummary = components["schemas"]["DocumentJson"];
export type DocumentList = components["schemas"]["ListJson_DocumentJson"];
export type DocumentPreviewValues = Record<string, string | boolean>;

export type DocumentListQuery = {
    search?: string;
    limit?: number;
    cursor?: string;
};

function fieldsBase(org: string, agent: string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/agents/${encodeURIComponent(agent)}/files`;
}

function fieldsPath(org: string, agent: string, file: string): string {
    return `${fieldsBase(org, agent)}/${encodeURIComponent(file)}/fields`;
}

function mapField(field: components["schemas"]["DocumentFieldJson"]): DocumentField {
    return {
        key: field.key,
        label: field.label,
        type: field.type === "boolean" ? "boolean" : "text",
        page: field.page,
        x: field.x,
        y: field.y,
        w: field.w,
        h: field.h,
    };
}

function mapFields(body: components["schemas"]["DocumentFieldsJson"]): DocumentFields {
    return {
        version: body.version,
        status: body.status === "unsupported" ? "unsupported" : "ready",
        reason: body.reason ?? null,
        signed: body.signed,
        pages: body.pages.map((page) => ({
            number: page.number,
            width: page.width,
            height: page.height,
        })),
        fields: body.fields.map(mapField),
        used_by: body.used_by.map((usage) => ({
            flow_id: usage.flow_id,
            name: usage.name,
        })),
    };
}

export async function readDocumentFields(
    org: string,
    agent: string,
    file: string,
): Promise<DocumentFields> {
    const body = await request<components["schemas"]["DocumentFieldsJson"]>(
        fieldsPath(org, agent, file),
    );
    return mapFields(body);
}

export async function saveDocumentFields(
    org: string,
    agent: string,
    file: string,
    fields: readonly DocumentField[],
    version: number,
): Promise<DocumentFields> {
    const body = await request<components["schemas"]["DocumentFieldsJson"]>(
        fieldsPath(org, agent, file),
        {
            method: "PUT",
            headers: {
                "content-type": "application/json",
                "if-match": String(version),
            },
            body: JSON.stringify({ fields }),
        },
    );
    return mapFields(body);
}

export async function previewDocumentFields(
    org: string,
    agent: string,
    file: string,
    fields: readonly DocumentField[],
    values: DocumentPreviewValues,
): Promise<Uint8Array> {
    const response = await requestFlow(`${fieldsPath(org, agent, file)}/preview`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({ fields, values }),
    });
    try {
        return new Uint8Array(await response.arrayBuffer());
    } catch (error) {
        const reason = error instanceof Error ? error.message : String(error);
        throw new ApiError(0, "network", translate("client.networkError", { reason }));
    }
}

export async function readDocumentContent(
    org: string,
    agent: string,
    file: string,
): Promise<Uint8Array> {
    const response = await requestBytes(`${fieldsBase(org, agent)}/${encodeURIComponent(file)}/content`);
    return response.bytes;
}

export async function listDocuments(
    org: string,
    query: DocumentListQuery = {},
): Promise<DocumentList> {
    const parameters = new URLSearchParams();
    if (query.search !== undefined && query.search !== "") {
        parameters.set("search", query.search);
    }
    if (query.limit !== undefined) {
        parameters.set("limit", String(query.limit));
    }
    if (query.cursor !== undefined && query.cursor !== "") {
        parameters.set("cursor", query.cursor);
    }
    const suffix = parameters.toString();
    const path = `/admin/v1/orgs/${encodeURIComponent(org)}/documents${suffix === "" ? "" : `?${suffix}`}`;
    return request<DocumentList>(path);
}

export async function getDocument(org: string, file: string): Promise<DocumentSummary> {
    return request<DocumentSummary>(
        `/admin/v1/orgs/${encodeURIComponent(org)}/documents/${encodeURIComponent(file)}`,
    );
}

export async function deleteDocument(org: string, agent: string, file: string): Promise<void> {
    await request<unknown>(`${fieldsBase(org, agent)}/${encodeURIComponent(file)}`, {
        method: "DELETE",
    });
}

export function documentInUseFlows(error: unknown): DocumentUsage[] | null {
    if (!(error instanceof ApiError) || error.code !== "document_in_use") return null;
    const details = error.details;
    if (details === null || typeof details !== "object") return [];
    const raw = (details as { flows?: unknown }).flows;
    if (!Array.isArray(raw)) return [];
    const flows: DocumentUsage[] = [];
    for (const item of raw) {
        if (item === null || typeof item !== "object") continue;
        const candidate = item as { flow_id?: unknown; name?: unknown };
        if (typeof candidate.flow_id !== "string" || typeof candidate.name !== "string") continue;
        flows.push({ flow_id: candidate.flow_id, name: candidate.name });
    }
    return flows;
}
