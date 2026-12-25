
import { describe, expect, it } from "vitest";
import { ApiError } from "./client";
import {
    SHOWN_CONFLICTS,
    LIMIT_IMPORT_BYTES,
    exportPath,
    importPath,
    backupFailure,
    tableName,
    exceedsLimit,
    overwriteRefusal,
    conflictText,
    sampleText,
} from "./backup";

describe("paths", () => {
    it("export without conversations has no query; with conversations, with_conversations=true", () => {
        expect(exportPath("org_1", false)).toBe("/admin/v1/orgs/org_1/backup");
        expect(exportPath("org_1", true)).toBe("/admin/v1/orgs/org_1/backup?with_conversations=true");
    });

    it("import goes to the org in the path", () => {
        expect(importPath("org_9")).toBe("/admin/v1/orgs/org_9/backup/import");
    });

    it("without authorization there is no query; with authorization, overwrite=true", () => {
        expect(importPath("org_9", false)).toBe("/admin/v1/orgs/org_9/backup/import");
        expect(importPath("org_9", true)).toBe("/admin/v1/orgs/org_9/backup/import?overwrite=true");
    });

    it("the org id is encoded in the path", () => {
        expect(exportPath("a/b", false)).toBe("/admin/v1/orgs/a%2Fb/backup");
    });
});

describe("limit and names", () => {
    it("the ceiling is 64 MB: exactly at the limit passes, one byte over does not", () => {
        expect(LIMIT_IMPORT_BYTES).toBe(64 * 1024 * 1024);
        expect(exceedsLimit(LIMIT_IMPORT_BYTES)).toBe(false);
        expect(exceedsLimit(LIMIT_IMPORT_BYTES + 1)).toBe(true);
    });

    it("a known table gets the operator name; an unknown one keeps the technical name", () => {
        expect(tableName("agents")).toBe("Assistants");
        expect(tableName("cart_items")).toBe("Cart items");
        expect(tableName("org_contacts")).toBe("Organization contacts");
        expect(tableName("org_contact_origins")).toBe("Organization contact origins");
        expect(tableName("channel_contacts")).toBe("Channel contacts");
        expect(tableName("channel_contact_sync")).toBe("Channel contact sync");
        expect(tableName("new_table")).toBe("new_table");
    });
});

describe("conflictText", () => {
    it("drops the backtick and swaps the table technical name for the operator one", () => {
        expect(conflictText("`product_categories` 01a1-x (the file id already exists)")).toBe(
            "Product categories: 01a1-x (the file id already exists)",
        );
    });

    it("text with no known table stays as it came, without backtick", () => {
        expect(conflictText("agent bia (slug)")).toBe("agent bia (slug)");
        expect(conflictText("`new_table` x")).toBe("new_table x");
    });
});

describe("backupFailure", () => {
    it("409 conflict lists up to 5 and adds the rest to 'and more'", () => {
        const items = ["a", "b", "c", "d", "e", "f", "g"];
        const failure = backupFailure(
            new ApiError(409, "conflict", "raw", { conflicts: items.slice(0, 5), conflicts_more: 2 }),
            "import",
        );
        expect(failure["title"]).toBe("Import refused");
        expect(failure.text).toMatch(/Nothing was written/);
        expect(failure["conflicts"]?.["items"]).toHaveLength(SHOWN_CONFLICTS);
        expect(failure["conflicts"]?.["more"]).toBe(2);
        expect(failure["canRetry"]).toBe(false);
    });

    it("400 invalid_backup with versions: carries both versions", () => {
        const failure = backupFailure(
            new ApiError(400, "invalid_backup", "raw", { version: 7, supported_version: 1 }),
            "import",
        );
        expect(failure["versions"]).toEqual({ "file": 7, "installation": 1 });
        expect(failure.text).not.toMatch(/raw/);
    });

    it("400 invalid_backup without versions invents no numbers", () => {
        const failure = backupFailure(new ApiError(400, "invalid_backup", "raw", null), "import");
        expect(failure["versions"]).toBeUndefined();
    });

    it("413 states the 64 MB limit and offers no retry", () => {
        const failure = backupFailure(new ApiError(413, "payload_too_large", "raw"), "import");
        expect(failure.text).toMatch(/64 MB/);
        expect(failure["canRetry"]).toBe(false);
    });

    it("401 asks to sign in again, without retrying", () => {
        const failure = backupFailure(new ApiError(401, "invalid_token", "raw"), "export");
        expect(failure["title"]).toBe("Session ended");
        expect(failure["canRetry"]).toBe(false);
    });

    it("403 and 500 can retry", () => {
        expect(backupFailure(new ApiError(403, "forbidden", "x"), "export")["canRetry"]).toBe(true);
        expect(backupFailure(new ApiError(500, "internal", "x"), "import")["canRetry"]).toBe(true);
    });

    it("404 says the organization does not exist", () => {
        const failure = backupFailure(new ApiError(404, "not_found", "x"), "export");
        expect(failure["title"]).toBe("Organization not found");
    });

    it("backup_incomplete explains the library with no content and offers no retry", () => {
        const failure = backupFailure(new ApiError(409, "backup_incomplete", "x", { name: "a.png" }), "export");
        expect(failure.text).toMatch(/library/);
        expect(failure.text).not.toMatch(/a\.png/);
        expect(failure["canRetry"]).toBe(false);
    });

    it("an error that is not from the API becomes a generic message", () => {
        const failure = backupFailure(new Error("messy"), "import");
        expect(failure.text).toBe("Something went wrong. Try again.");
        expect(failure["canRetry"]).toBe(true);
    });

    it("without a server it asks to check whether the instance is running", () => {
        const failure = backupFailure(new ApiError(0, "network", "x"), "export");
        expect(failure.text).toMatch(/Could not reach the instance/);
    });
});

describe("overwrite refusal (HR-48e-4)", () => {
    it("reads tables, total and examples from the detail, by the import_overwrites code", () => {
        const refusal = overwriteRefusal(
            new ApiError(409, "import_overwrites", "x", {
                tables: { agents: 1, products: 3 },
                "lines": 4,
                "examples": ["agents: bia", "products: pest_control"],
            }),
        );
        expect(refusal).toEqual({
            tables: { agents: 1, products: 3 },
            "lines": 4,
            "examples": ["agents: bia", "products: pest_control"],
        });
    });

    it("limits the examples to 5 and discards tables with an invalid value", () => {
        const refusal = overwriteRefusal(
            new ApiError(409, "import_overwrites", "x", {
                tables: { agents: 2, products: "three", zero: 0 },
                "examples": ["a: 1", "a: 2", "a: 3", "a: 4", "a: 5", "a: 6"],
            }),
        );
        expect(refusal?.tables).toEqual({ agents: 2 });
        expect(refusal?.["lines"]).toBe(2);
        expect(refusal?.["examples"]).toHaveLength(5);
    });

    it("is not an overwrite refusal: name conflict, other status or an error that is not from the API", () => {
        expect(overwriteRefusal(new ApiError(409, "conflict", "x", {}))).toBeNull();
        expect(overwriteRefusal(new ApiError(400, "import_overwrites", "x", {}))).toBeNull();
        expect(overwriteRefusal(new Error("loose"))).toBeNull();
    });

    it("an example becomes the table operator name; with no known table it stays as it came", () => {
        expect(sampleText("agents: bia")).toBe("Assistants: bia");
        expect(sampleText("product_categories: Pest control")).toBe("Product categories: Pest control");
        expect(sampleText("`new_table`: x")).toBe("new_table: x");
        expect(sampleText("no colon")).toBe("no colon");
    });

    it("the generic refusal failure offers no retry", () => {
        const failure = backupFailure(new ApiError(409, "import_overwrites", "x", null), "import");
        expect(failure["title"]).toBe("This import will overwrite what already exists");
        expect(failure["canRetry"]).toBe(false);
    });
});
