import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError, setToken } from "./client";
import {
    deleteDocument,
    documentInUseFlows,
    getDocument,
    listDocuments,
    previewDocumentFields,
    readDocumentContent,
    readDocumentFields,
    saveDocumentFields,
    type DocumentField,
} from "./documentFields";
import { FakeServer, apiError } from "../testing/server";

const ORG = "org 1";
const AGENT = "ag/1";
const FILE = "arq_1";
const FIELDS_PATH = "/admin/v1/orgs/org%201/agents/ag%2F1/files/arq_1/fields";

const FIELD: DocumentField = {
    key: "name",
    label: "Name",
    type: "text",
    page: 1,
    x: 0.1,
    y: 0.2,
    w: 0.4,
    h: 0.05,
};

const FIELDS_BODY = {
    version: 3,
    status: "ready",
    reason: null,
    signed: false,
    pages: [{ number: 1, width: 595, height: 842 }],
    fields: [FIELD],
    used_by: [{ flow_id: "flow_1", name: "Proposal" }],
};

afterEach(() => {
    setToken(null);
    vi.unstubAllGlobals();
});

describe("document fields client", () => {
    it("reads the fields with the encoded org, agent and file path", async () => {
        const server = new FakeServer()
            .respond("GET", FIELDS_PATH, {
                status: 200,
                body: FIELDS_BODY,
                headers: { etag: '"3"' },
            })
            .install();

        const result = await readDocumentFields(ORG, AGENT, FILE);

        expect(server.callsFor("GET", FIELDS_PATH)).toHaveLength(1);
        expect(result).toEqual({
            version: 3,
            status: "ready",
            reason: null,
            signed: false,
            pages: [{ number: 1, width: 595, height: 842 }],
            fields: [FIELD],
            used_by: [{ flow_id: "flow_1", name: "Proposal" }],
        });
    });

    it("maps an unsupported document with its reason and no pages", async () => {
        new FakeServer()
            .respond("GET", FIELDS_PATH, {
                status: 200,
                body: {
                    version: 1,
                    status: "unsupported",
                    reason: "encrypted",
                    signed: false,
                    pages: [],
                    fields: [],
                    used_by: [],
                },
            })
            .install();

        const result = await readDocumentFields(ORG, AGENT, FILE);

        expect(result.status).toBe("unsupported");
        expect(result.reason).toBe("encrypted");
        expect(result.pages).toEqual([]);
    });

    it("saves with the version in If-Match and the fields body", async () => {
        const server = new FakeServer()
            .respond("PUT", FIELDS_PATH, {
                status: 200,
                body: { ...FIELDS_BODY, version: 4 },
                headers: { etag: '"4"' },
            })
            .install();

        const result = await saveDocumentFields(ORG, AGENT, FILE, [FIELD], 3);

        const call = server.callsFor("PUT", FIELDS_PATH)[0];
        expect(call?.headers["if-match"]).toBe("3");
        expect(call?.headers["content-type"]).toBe("application/json");
        expect(call?.body).toEqual({ fields: [FIELD] });
        expect(result.version).toBe(4);
    });

    it("surfaces the 412 conflict as an ApiError", async () => {
        new FakeServer()
            .respond("PUT", FIELDS_PATH, apiError(412, "version_conflict", "old version", {
                expected_version: 3,
                current_version: 4,
            }))
            .install();

        await expect(saveDocumentFields(ORG, AGENT, FILE, [], 3)).rejects.toMatchObject({
            status: 412,
            code: "version_conflict",
            details: { expected_version: 3, current_version: 4 },
        });
    });

    it("previews the PDF through the server route with fields and values", async () => {
        const server = new FakeServer()
            .respond("POST", `${FIELDS_PATH}/preview`, {
                status: 200,
                text: "%PDF-1.4 preview",
                headers: { "content-type": "application/pdf" },
            })
            .install();

        const bytes = await previewDocumentFields(ORG, AGENT, FILE, [FIELD], {
            name: "Ada",
        });

        const call = server.callsFor("POST", `${FIELDS_PATH}/preview`)[0];
        expect(call?.headers["content-type"]).toBe("application/json");
        expect(call?.body).toEqual({ fields: [FIELD], values: { name: "Ada" } });
        expect(server.callsFor("PUT", FIELDS_PATH)).toHaveLength(0);
        expect(new TextDecoder().decode(bytes)).toBe("%PDF-1.4 preview");
    });

    it("reports text_does_not_fit with the field keys", async () => {
        new FakeServer()
            .respond(
                "POST",
                `${FIELDS_PATH}/preview`,
                apiError(422, "text_does_not_fit", "text does not fit", {
                    fields: ["name", "consent"],
                }),
            )
            .install();

        const failure = await previewDocumentFields(ORG, AGENT, FILE, [FIELD], {
            name: "A very long value",
        }).catch((error: unknown) => error);

        expect(failure).toBeInstanceOf(ApiError);
        const apiErrorValue = failure as ApiError;
        expect(apiErrorValue.status).toBe(422);
        expect(apiErrorValue.code).toBe("text_does_not_fit");
        expect(apiErrorValue.details).toEqual({ fields: ["name", "consent"] });
    });

    it("downloads the original PDF content bytes", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org%201/agents/ag%2F1/files/arq_1/content", {
                status: 200,
                text: "%PDF-1.4 original",
                headers: { "content-type": "application/pdf" },
            })
            .install();

        const bytes = await readDocumentContent(ORG, AGENT, FILE);

        expect(server.callsFor("GET", "/files/arq_1/content")).toHaveLength(1);
        expect(new TextDecoder().decode(bytes)).toBe("%PDF-1.4 original");
    });
});

describe("organization documents client", () => {
    it("lists documents with search, limit and cursor", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org%201/documents?", {
                status: 200,
                body: {
                    items: [
                        {
                            id: "arq_1",
                            name: "proposal.pdf",
                            agent: { id: "ag_1", name: "Bia" },
                            status: "ready",
                            version: 2,
                            fields: [{ key: "name", label: "Name", type: "text", page: 1 }],
                        },
                    ],
                    next_cursor: "cursor_2",
                },
            })
            .install();

        const page = await listDocuments(ORG, {
            search: "proposal & co",
            limit: 50,
            cursor: "cursor_1",
        });

        const call = server.callsFor("GET", "/admin/v1/orgs/org%201/documents")[0];
        expect(call?.url).toContain("search=proposal+%26+co");
        expect(call?.url).toContain("limit=50");
        expect(call?.url).toContain("cursor=cursor_1");
        expect(page.items).toHaveLength(1);
        expect(page.next_cursor).toBe("cursor_2");
    });

    it("reads one document by id", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org%201/documents/arq_1", {
                status: 200,
                body: {
                    id: "arq_1",
                    name: "proposal.pdf",
                    agent: { id: "ag_1", name: "Bia" },
                    status: "ready",
                    version: 2,
                    fields: [],
                },
            })
            .install();

        const document = await getDocument(ORG, FILE);

        expect(server.callsFor("GET", "/documents/arq_1")).toHaveLength(1);
        expect(document.name).toBe("proposal.pdf");
    });

    it("deletes a document and reads the blocking flows from a 409", async () => {
        const server = new FakeServer()
            .respond("DELETE", "/files/arq_1", {
                status: 409,
                body: {
                    code: "document_in_use",
                    message: "this document is used by an active flow or execution",
                    details: {
                        flows: [{ flow_id: "flow_1", name: "Proposal" }],
                    },
                },
            })
            .respond("DELETE", "/files/arq_2", { status: 200, body: { deleted: true } })
            .install();

        const failure = await deleteDocument(ORG, AGENT, FILE).catch((error: unknown) => error);
        expect(documentInUseFlows(failure)).toEqual([
            { flow_id: "flow_1", name: "Proposal" },
        ]);
        expect(documentInUseFlows(new ApiError(500, "internal", "boom"))).toBeNull();

        await expect(deleteDocument(ORG, AGENT, "arq_2")).resolves.toBeUndefined();
        expect(server.callsFor("DELETE", "/files/arq_1")).toHaveLength(1);
        expect(server.callsFor("DELETE", "/files/arq_2")).toHaveLength(1);
    });
});
