import { describe, expect, it, vi } from "vitest";
import { ModuleError } from "./contract";
import { loadExternalModule, loadModuleManifest, parseModuleManifest } from "./manifest";

const ORIGIN = "http://localhost:3000";
const ASSETS = "/_sample-mod/";

function manifest(overrides: Record<string, unknown> = {}): Record<string, unknown> {
    return {
        abi: 1,
        entry: "/_sample-mod/assets/entry-abc.js",
        build_id: "build_1",
        ...overrides,
    };
}

function jsonResponse(status: number, body: unknown): Response {
    return {
        status,
        ok: status >= 200 && status < 300,
        headers: new Headers({ "content-type": "application/json" }),
        text: async () => JSON.stringify(body),
    } as unknown as Response;
}

describe("parseModuleManifest", () => {
    it("accepts a manifest bound to the assets prefix", () => {
        expect(parseModuleManifest(manifest(), ASSETS, ORIGIN)).toEqual({
            abi: 1,
            entry: "/_sample-mod/assets/entry-abc.js",
            build_id: "build_1",
        });
    });

    it("refuses an abi mismatch", () => {
        expect(() => parseModuleManifest(manifest({ abi: 2 }), ASSETS, ORIGIN)).toThrowError(
            new ModuleError("incompatible_abi"),
        );
        expect(() =>
            parseModuleManifest(manifest({ abi: undefined }), ASSETS, ORIGIN),
        ).toThrowError(new ModuleError("incompatible_abi"));
    });

    it("refuses entries outside the assets prefix", () => {
        for (const entry of [
            "/_sample-mod/main.js",
            "/_other-mod/assets/entry.js",
            "/_sample-mod/assets/sub/entry.js",
            "/_sample-mod/assets/entry.txt",
        ]) {
            expect(() =>
                parseModuleManifest(manifest({ entry }), ASSETS, ORIGIN),
            ).toThrowError(new ModuleError("invalid_entry"));
        }
    });

    it("refuses entries with query, fragment or foreign origin", () => {
        for (const entry of [
            "/_sample-mod/assets/entry.js?v=1",
            "/_sample-mod/assets/entry.js#frag",
            "https://evil.example/_sample-mod/assets/entry.js",
            "//evil.example/_sample-mod/assets/entry.js",
        ]) {
            expect(() =>
                parseModuleManifest(manifest({ entry }), ASSETS, ORIGIN),
            ).toThrowError(new ModuleError("invalid_entry"));
        }
    });

    it("refuses an invalid build id", () => {
        expect(() =>
            parseModuleManifest(manifest({ build_id: "bad build" }), ASSETS, ORIGIN),
        ).toThrowError(new ModuleError("invalid_build"));
    });
});

describe("loadModuleManifest", () => {
    it("fetches manifest.json below the assets prefix", async () => {
        const fetcher = vi.fn(async () => jsonResponse(200, manifest()));
        const loaded = await loadModuleManifest(ASSETS, { fetcher });
        expect(loaded.entry).toBe("/_sample-mod/assets/entry-abc.js");
        expect(
            (fetcher.mock.calls[0] as unknown as [string, RequestInit] | undefined)?.[0],
        ).toBe("/_sample-mod/manifest.json");
    });

    it("types a fetch failure", async () => {
        const fetcher = vi.fn(async () => jsonResponse(503, { code: "down" }));
        await expect(loadModuleManifest(ASSETS, { fetcher })).rejects.toEqual(
            new ModuleError("manifest_unavailable", 503),
        );
    });
});

describe("loadExternalModule", () => {
    function jsResponse(): Response {
        return {
            status: 200,
            ok: true,
            headers: new Headers({ "content-type": "text/javascript" }),
            text: async () => "",
        } as unknown as Response;
    }

    it("loads a module below the assets prefix", async () => {
        const fetcher = vi.fn(async () => jsResponse());
        const mount = vi.fn(() => ({ update: () => undefined, unmount: () => undefined }));
        const importer = vi.fn(async () => ({ MODULE_ABI: 1, mount }));
        const loaded = await loadExternalModule("/_sample-mod/assets/entry.js", ASSETS, {
            fetcher,
            importer,
        });
        expect(loaded.mount).toBe(mount);
    });

    it("refuses an entry outside the assets prefix before fetching", async () => {
        const fetcher = vi.fn(async () => jsResponse());
        await expect(
            loadExternalModule("/_other-mod/assets/entry.js", ASSETS, { fetcher }),
        ).rejects.toEqual(new ModuleError("invalid_entry"));
        expect(fetcher).not.toHaveBeenCalled();
    });

    it("refuses a declared abi mismatch", async () => {
        const fetcher = vi.fn(async () => jsResponse());
        const importer = vi.fn(async () => ({ MODULE_ABI: 2, mount: () => undefined }));
        await expect(
            loadExternalModule("/_sample-mod/assets/entry.js", ASSETS, { fetcher, importer }),
        ).rejects.toEqual(new ModuleError("incompatible_abi"));
    });

    it("refuses a non-function mount export", async () => {
        const fetcher = vi.fn(async () => jsResponse());
        const importer = vi.fn(async () => ({ MODULE_ABI: 1 }));
        await expect(
            loadExternalModule("/_sample-mod/assets/entry.js", ASSETS, { fetcher, importer }),
        ).rejects.toEqual(new ModuleError("invalid_module"));
    });
});
