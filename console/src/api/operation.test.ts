
import { afterEach, describe, expect, it, vi } from "vitest";
import { ApiError } from "./client";
import {
    fetchMetrics,
    fetchHealth,
    parseMetrics,
    parseReport,
    listPlugins,
    reloadCluster,
} from "./operation";
import { FakeServer, apiError } from "../testing/server";

afterEach(() => {
    vi.unstubAllGlobals();
});

const HEALTH_OK = {
    status: "ok",
    version: "0.9.1",
    uptime_seconds: 3725,
    databases: { harness: 12, rag: 3 },
};

describe("parseMetrics", () => {
    it("reads only the names the screen explains and ignores comments, histograms and broken lines", () => {
        const text = [
            "# HELP poph_turn_queue Turns waiting in the queue.",
            "# TYPE poph_turn_queue gauge",
            "poph_turn_queue 4",
            "poph_output_queue 0",
            'poph_latency_step_seconds_bucket{step="llm",le="0.5"} 9',
            "poph_latency_step_seconds_sum 1.25",
            "poph_tokens_total 1500",
            "poph_calls_llm_total NaN",
            "poph_metric_that_does_not_exist 7",
            "line with no value",
            "",
        ].join("\n");

        expect(parseMetrics(text)).toEqual({
            "queueTurns": 4,
            "queueOutput": 0,
            tokens: 1500,
        });
    });

    it("returns empty when the text has no known name (the screen shows 'not reported')", () => {
        expect(parseMetrics("# nothing here\n")).toEqual({});
    });
});

describe("fetchHealth", () => {
    it("200 becomes the ok situation with the body", async () => {
        const server = new FakeServer()["respond"]("GET", "/healthz", { status: 200, "body": HEALTH_OK })["install"]();

        const response = await fetchHealth();

        expect(response.situation).toBe("ok");
        expect(response["health"].version).toBe("0.9.1");
        expect(server["callsFor"]("GET", "/healthz")).toHaveLength(1);
    });

    it("503 with a body becomes the degraded situation, without discarding the summary", async () => {
        new FakeServer()["respond"]("GET", "/healthz", {
                status: 503,
                "body": { ...HEALTH_OK, status: "degraded" },
            })["install"]();

        const response = await fetchHealth();

        expect(response.situation).toBe("degraded");
        expect(response["health"].databases.harness).toBe(12);
    });

    it("500 with no summary becomes an error with the status", async () => {
        new FakeServer()["respond"]("GET", "/healthz", apiError(500, "internal", "failure"))["install"]();

        await expect(fetchHealth()).rejects.toMatchObject({ status: 500 });
    });

    it("no connection to the server becomes a network error (status 0)", async () => {
        vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new TypeError("Failed to fetch"))));

        const failure = await fetchHealth().catch((error: unknown) => error);

        expect(failure).toBeInstanceOf(ApiError);
        expect((failure as ApiError)["noServer"]).toBe(true);
    });
});

describe("fetchMetrics", () => {
    it("reads the /metrics text without trying to read it as JSON", async () => {
        new FakeServer()["respond"]("GET", "/metrics", {
                status: 200,
                text: "poph_turn_queue 2\npoph_agents_loaded 1\n",
            })["install"]();

        expect(await fetchMetrics()).toEqual({ "queueTurns": 2, "agentsLoaded": 1 });
    });

    it("status diferente de 200 vira erro", async () => {
        new FakeServer()["respond"]("GET", "/metrics", { status: 500, "body": { code: "x", message: "y" } })["install"]();

        await expect(fetchMetrics()).rejects.toMatchObject({ status: 500 });
    });
});

describe("listPlugins (HR-48c)", () => {
    it("calls the org list with the session token and keeps the received order", async () => {
        const server = new FakeServer()["respond"]("GET", "/admin/v1/orgs/org_1/manifests", {
                status: 200,
                "body": {
                    items: [
                        { kind: "eco", situation: "ok", name: "Eco", version: "0.1.0" },
                        { kind: "whatsapp", situation: "unavailable", message: "no answer" },
                    ],
                },
            })["install"]();

        const items = await listPlugins("org_1");

        expect(items).toEqual([
            { kind: "eco", situation: "ok", name: "Eco", version: "0.1.0" },
            { kind: "whatsapp", situation: "unavailable", message: "no answer" },
        ]);
        expect(server["calls"][0]?.url).toBe("/admin/v1/orgs/org_1/manifests");
    });

    it("an unavailable plugin with no message gets the operation phrase, with no name or version", async () => {
        new FakeServer()["respond"]("GET", "/manifests", {
                status: 200,
                "body": { items: [{ kind: "broken", situation: "unavailable" }] },
            })["install"]();

        const [item] = await listPlugins("org_1");

        expect(item?.situation).toBe("unavailable");
        expect(item?.message).toMatch(/did not respond/);
        expect(item?.name).toBeUndefined();
        expect(item?.version).toBeUndefined();
    });

    it("an item with no text type is discarded, and a situation that is not ok becomes unavailable", async () => {
        new FakeServer()["respond"]("GET", "/manifests", {
                status: 200,
                "body": {
                    items: [
                        { situation: "ok", name: "No kind" },
                        null,
                        { kind: 7, situation: "ok" },
                        { kind: "strange", situation: "maybe", message: "something" },
                    ],
                },
            })["install"]();

        const items = await listPlugins("org_1");

        expect(items).toEqual([{ kind: "strange", situation: "unavailable", message: "something" }]);
    });

    it("a response with no items becomes an empty list, not an error", async () => {
        new FakeServer()["respond"]("GET", "/manifests", { status: 200, "body": {} })["install"]();

        expect(await listPlugins("org_1")).toEqual([]);
    });

    it("403 from another org arrives as an API error, for the screen to explain", async () => {
        new FakeServer()["respond"]("GET", "/manifests", apiError(403, "forbidden", "another org"))["install"]();

        await expect(listPlugins("org_2")).rejects.toMatchObject({ status: 403 });
    });
});

describe("reloadCluster (HR-48f)", () => {
    const CLUSTER_MAP = {
        "mode": "cluster",
        instance_id: "a",
        default_instance: "a",
        "secret_configured": true,
        "instances": [
            { id: "a", url: "http://a.internal:8080", local: true },
            { id: "b", url: "http://b.internal:8080", local: false },
        ],
        orgs: { org_1: "a", org_2: "b" },
    };
    const SINGLE_MAP = {
        "mode": "instancia_unica",
        instance_id: "",
        default_instance: null,
        "secret_configured": false,
        "instances": [],
        orgs: {},
    };

    it("POSTs to the global route, with no body, and returns the typed report", async () => {
        const server = new FakeServer()["respond"]("POST", "/admin/v1/cluster/reload", {
                status: 200,
                "body": {
                    "changed": true,
                    "fingerprint_before": "aaaa1111bbbb2222",
                    "fingerprint_after": "cccc3333dddd4444",
                    "before": SINGLE_MAP,
                    "after": CLUSTER_MAP,
                    "orgs_that_swapped": [{ org: "org_2", from: null, to: "b" }],
                    "instances_added": ["b"],
                    "instances_removed": [],
                },
            })["install"]();

        const report = await reloadCluster();

        const call = server["callsFor"]("POST", "/admin/v1/cluster/reload")[0];
        expect(call?.["method"]).toBe("POST");
        expect(call?.["raw"]).toBeUndefined();
        expect(report["changed"]).toBe(true);
        expect(report["printBefore"]).toBe("aaaa1111bbbb2222");
        expect(report["printAfter"]).toBe("cccc3333dddd4444");
        expect(report["before"]["mode"]).toBe("instancia_unica");
        expect(report["after"]).toMatchObject({
            "mode": "cluster",
            "localInstance": "a",
            "instanceDefault": "a",
            "secretConfigured": true,
            "quantityOrgs": 2,
            "instances": [
                { id: "a", local: true },
                { id: "b", local: false },
            ],
        });
        expect(report["orgsChanged"]).toEqual([{ org: "org_2", from: null, to: "b" }]);
        expect(report["instancesAdded"]).toEqual(["b"]);
        expect(report["instancesRemoved"]).toEqual([]);
    });

    it("does not carry the instance addresses into the result", async () => {
        new FakeServer()["respond"]("POST", "/admin/v1/cluster/reload", {
                status: 200,
                "body": { "changed": false, "fingerprint_before": "x", "fingerprint_after": "x", "before": CLUSTER_MAP, "after": CLUSTER_MAP, "orgs_that_swapped": [], "instances_added": [], "instances_removed": [] },
            })["install"]();

        const report = await reloadCluster();

        expect(JSON.stringify(report)).not.toContain("internal:8080");
    });

    it("400 invalid_cluster comes out as an ApiError with the problem list in the details", async () => {
        new FakeServer()["respond"](
                "POST",
                "/admin/v1/cluster/reload",
                apiError(400, "invalid_cluster", "invalid cluster.toml: instance with no address", {
                    "file": "/etc/poph/cluster.toml",
                    "problems": ["instance 'b' has no address", "'org_9' points to an instance that does not exist"],
                }),
            )["install"]();

        const error = await reloadCluster().catch((e: unknown) => e);

        expect(error).toBeInstanceOf(ApiError);
        expect((error as ApiError).status).toBe(400);
        expect((error as ApiError)["code"]).toBe("invalid_cluster");
        expect((error as ApiError)["details"]).toMatchObject({
            "problems": ["instance 'b' has no address", "'org_9' points to an instance that does not exist"],
        });
    });

    it("403 comes out as an ApiError with status 403 (org token)", async () => {
        new FakeServer()["respond"]("POST", "/admin/v1/cluster/reload", apiError(403, "forbidden", "org token"))["install"]();

        const error = await reloadCluster().catch((e: unknown) => e);

        expect((error as ApiError).status).toBe(403);
    });

    it("a success body without the expected summary becomes a format error, not an invented result", async () => {
        new FakeServer()["respond"]("POST", "/admin/v1/cluster/reload", { status: 200, "body": { ok: true } })["install"]();

        const error = await reloadCluster().catch((e: unknown) => e);

        expect(error).toBeInstanceOf(ApiError);
        expect((error as ApiError)["code"]).toBe("format");
    });
});

describe("parseReport (HR-48f)", () => {
    it("single instance mode with no local id and no default", () => {
        const report = parseReport({
            "changed": false,
            "fingerprint_before": "f",
            "fingerprint_after": "f",
            "before": { "mode": "instancia_unica", instance_id: "", default_instance: null, "secret_configured": false, "instances": [], orgs: {} },
            "after": { "mode": "instancia_unica", instance_id: "", default_instance: null, "secret_configured": false, "instances": [], orgs: {} },
            "orgs_that_swapped": [],
            "instances_added": [],
            "instances_removed": [],
        });

        expect(report["after"]).toEqual({
            "mode": "instancia_unica",
            "localInstance": "",
            "instanceDefault": null,
            "secretConfigured": false,
            "instances": [],
            "quantityOrgs": 0,
        });
        expect(report["orgsChanged"]).toEqual([]);
    });

    it("malformed items in lists are discarded without breaking the read", () => {
        const report = parseReport({
            "changed": true,
            "fingerprint_before": "a",
            "fingerprint_after": "b",
            "before": { "mode": "cluster", instance_id: "a", "instances": [null, "x", { id: "a", local: true }], orgs: null },
            "after": { "mode": "cluster", instance_id: "a", "instances": [], orgs: { org_1: "a" } },
            "orgs_that_swapped": [null, { org: "org_1", from: "b", to: null }],
            "instances_added": ["c", 7],
            "instances_removed": null,
        });

        expect(report["before"]["instances"]).toEqual([{ id: "a", local: true }]);
        expect(report["before"]["quantityOrgs"]).toBe(0);
        expect(report["orgsChanged"]).toEqual([{ org: "org_1", from: "b", to: null }]);
        expect(report["instancesAdded"]).toEqual(["c"]);
        expect(report["instancesRemoved"]).toEqual([]);
    });

    it("a body that is not an object throws a format error", () => {
        expect(() => parseReport(undefined)).toThrow(ApiError);
        expect(() => parseReport({ "changed": "yes" })).toThrow(ApiError);
    });
});

describe("error messages", () => {
    it("health with an error speaks English in both cases", async () => {
        new FakeServer()["respond"]("GET", "/healthz", apiError(500, "internal", "failure"))["install"]();
        await expect(fetchHealth()).rejects.toThrow(/answered 500 to the health request/);

        new FakeServer()["respond"]("GET", "/healthz", { status: 200, "body": { status: "ok" } })["install"]();
        await expect(fetchHealth()).rejects.toThrow(/answered 200 without the health summary/);
    });

    it("metrics with an error and a network drop speak English", async () => {
        new FakeServer()["respond"]("GET", "/metrics", apiError(503, "unavailable", "failure"))["install"]();
        await expect(fetchMetrics()).rejects.toThrow(/answered 503 to the metrics request/);
    });

    it("a plugin with no answer uses the fallback phrase", async () => {
        new FakeServer()["respond"]("GET", "/manifests", { status: 200, "body": { items: [{ kind: "eco", situation: "unavailable" }] } })["install"]();

        const [item] = await listPlugins("org_1");
        expect(item?.message).toMatch(/check the program declared in the instance configuration/);
    });

    it("a reload without the expected summary speaks English", () => {
        expect(() => parseReport({})).toThrow(/without the expected summary/);
    });
});
