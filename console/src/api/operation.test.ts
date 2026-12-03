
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
import { setLocale } from "../i18n";

afterEach(() => {
    vi.unstubAllGlobals();
});

const HEALTH_OK = {
    status: "ok",
    version: "0.9.1",
    uptime_seconds: 3725,
    databases: { harness: 12, rag: 3 },
};

describe("interpretarMetricas", () => {
    it("lê só os nomes que a tela explica e ignora comentários, histogramas e linhas quebradas", () => {
        const text = [
            "# HELP poph_turn_queue Turnos esperando na fila.",
            "# TYPE poph_turn_queue gauge",
            "poph_turn_queue 4",
            "poph_output_queue 0",
            'poph_latency_step_seconds_bucket{step="llm",le="0.5"} 9',
            "poph_latency_step_seconds_sum 1.25",
            "poph_tokens_total 1500",
            "poph_calls_llm_total NaN",
            "poph_metric_that_does_not_exist 7",
            "linha sem valor",
            "",
        ].join("\n");

        expect(parseMetrics(text)).toEqual({
            "queueTurns": 4,
            "queueOutput": 0,
            tokens: 1500,
        });
    });

    it("devolve vazio quando o texto não tem nenhum nome conhecido (a tela mostra 'não informado')", () => {
        expect(parseMetrics("# nada aqui\n")).toEqual({});
    });
});

describe("consultarSaude", () => {
    it("200 vira situação ok com o corpo", async () => {
        const server = new FakeServer()["respond"]("GET", "/healthz", { status: 200, "body": HEALTH_OK })["install"]();

        const response = await fetchHealth();

        expect(response.situation).toBe("ok");
        expect(response["health"].version).toBe("0.9.1");
        expect(server["callsFor"]("GET", "/healthz")).toHaveLength(1);
    });

    it("503 com corpo vira situação degradada, sem jogar fora o resumo", async () => {
        new FakeServer()["respond"]("GET", "/healthz", {
                status: 503,
                "body": { ...HEALTH_OK, status: "degraded" },
            })["install"]();

        const response = await fetchHealth();

        expect(response.situation).toBe("degraded");
        expect(response["health"].databases.harness).toBe(12);
    });

    it("500 sem resumo vira erro com o status", async () => {
        new FakeServer()["respond"]("GET", "/healthz", apiError(500, "interno", "failure"))["install"]();

        await expect(fetchHealth()).rejects.toMatchObject({ status: 500 });
    });

    it("sem conexão com o servidor vira erro de rede (status 0)", async () => {
        vi.stubGlobal("fetch", vi.fn(() => Promise.reject(new TypeError("Failed to fetch"))));

        const failure = await fetchHealth().catch((error: unknown) => error);

        expect(failure).toBeInstanceOf(ApiError);
        expect((failure as ApiError)["noServer"]).toBe(true);
    });
});

describe("consultarMetricas", () => {
    it("lê o texto do /metrics sem tentar interpretar como JSON", async () => {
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

describe("listarPlugins (HR-48c)", () => {
    it("chama a lista da org com o token da sessão e mantém a ordem recebida", async () => {
        const server = new FakeServer()["respond"]("GET", "/admin/v1/orgs/org_1/manifests", {
                status: 200,
                "body": {
                    items: [
                        { kind: "eco", situation: "ok", name: "Eco", version: "0.1.0" },
                        { kind: "whatsapp", situation: "unavailable", message: "sem resposta" },
                    ],
                },
            })["install"]();

        const items = await listPlugins("org_1");

        expect(items).toEqual([
            { kind: "eco", situation: "ok", name: "Eco", version: "0.1.0" },
            { kind: "whatsapp", situation: "unavailable", message: "sem resposta" },
        ]);
        expect(server["calls"][0]?.url).toBe("/admin/v1/orgs/org_1/manifests");
    });

    it("plugin indisponível sem mensagem ganha a frase de operação, sem nome nem versão", async () => {
        new FakeServer()["respond"]("GET", "/manifests", {
                status: 200,
                "body": { items: [{ kind: "quebrado", situation: "unavailable" }] },
            })["install"]();

        const [item] = await listPlugins("org_1");

        expect(item?.situation).toBe("unavailable");
        expect(item?.message).toMatch(/não respondeu/);
        expect(item?.name).toBeUndefined();
        expect(item?.version).toBeUndefined();
    });

    it("item sem tipo de texto é descartado, e situação que não é ok vira indisponível", async () => {
        new FakeServer()["respond"]("GET", "/manifests", {
                status: 200,
                "body": {
                    items: [
                        { situation: "ok", name: "Sem tipo" },
                        null,
                        { kind: 7, situation: "ok" },
                        { kind: "estranho", situation: "talvez", message: "algo" },
                    ],
                },
            })["install"]();

        const items = await listPlugins("org_1");

        expect(items).toEqual([{ kind: "estranho", situation: "unavailable", message: "algo" }]);
    });

    it("resposta sem items vira lista vazia, não erro", async () => {
        new FakeServer()["respond"]("GET", "/manifests", { status: 200, "body": {} })["install"]();

        expect(await listPlugins("org_1")).toEqual([]);
    });

    it("403 de outra org chega como erro da API, para a tela explicar", async () => {
        new FakeServer()["respond"]("GET", "/manifests", apiError(403, "forbidden", "outra org"))["install"]();

        await expect(listPlugins("org_2")).rejects.toMatchObject({ status: 403 });
    });
});

describe("recarregarCluster (HR-48f)", () => {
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

    it("faz POST na rota global, sem corpo, e devolve o relatório tipado", async () => {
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

    it("não leva o endereço das instâncias para o resultado", async () => {
        new FakeServer()["respond"]("POST", "/admin/v1/cluster/reload", {
                status: 200,
                "body": { "changed": false, "fingerprint_before": "x", "fingerprint_after": "x", "before": CLUSTER_MAP, "after": CLUSTER_MAP, "orgs_that_swapped": [], "instances_added": [], "instances_removed": [] },
            })["install"]();

        const report = await reloadCluster();

        expect(JSON.stringify(report)).not.toContain("internal:8080");
    });

    it("400 cluster_invalido sai como ErroApi com a lista de problemas em detalhes", async () => {
        new FakeServer()["respond"](
                "POST",
                "/admin/v1/cluster/reload",
                apiError(400, "invalid_cluster", "cluster.toml inválido: instância sem endereço", {
                    "file": "/etc/poph/cluster.toml",
                    "problems": ["instância 'b' sem endereço", "org 'org_9' aponta para instância inexistente"],
                }),
            )["install"]();

        const error = await reloadCluster().catch((e: unknown) => e);

        expect(error).toBeInstanceOf(ApiError);
        expect((error as ApiError).status).toBe(400);
        expect((error as ApiError)["code"]).toBe("invalid_cluster");
        expect((error as ApiError)["details"]).toMatchObject({
            "problems": ["instância 'b' sem endereço", "org 'org_9' aponta para instância inexistente"],
        });
    });

    it("403 sai como ErroApi com status 403 (token de org)", async () => {
        new FakeServer()["respond"]("POST", "/admin/v1/cluster/reload", apiError(403, "forbidden", "token de org"))["install"]();

        const error = await reloadCluster().catch((e: unknown) => e);

        expect((error as ApiError).status).toBe(403);
    });

    it("corpo de sucesso sem o resumo esperado vira erro de formato, não resultado inventado", async () => {
        new FakeServer()["respond"]("POST", "/admin/v1/cluster/reload", { status: 200, "body": { ok: true } })["install"]();

        const error = await reloadCluster().catch((e: unknown) => e);

        expect(error).toBeInstanceOf(ApiError);
        expect((error as ApiError)["code"]).toBe("format");
    });
});

describe("interpretarRelatorio (HR-48f)", () => {
    it("modo instância única sem id local e sem padrão", () => {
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

    it("itens malformados em listas são descartados sem derrubar a leitura", () => {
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

    it("corpo que não é objeto lança erro de formato", () => {
        expect(() => parseReport(undefined)).toThrow(ApiError);
        expect(() => parseReport({ "changed": "sim" })).toThrow(ApiError);
    });
});

describe("mensagens em en-US", () => {
    afterEach(() => setLocale("pt-BR"));

    it("saúde com erro fala inglês nos dois casos", async () => {
        setLocale("en-US");
        new FakeServer()["respond"]("GET", "/healthz", apiError(500, "interno", "failure"))["install"]();
        await expect(fetchHealth()).rejects.toThrow(/answered 500 to the health request/);

        new FakeServer()["respond"]("GET", "/healthz", { status: 200, "body": { status: "ok" } })["install"]();
        await expect(fetchHealth()).rejects.toThrow(/answered 200 without the health summary/);
    });

    it("métricas com erro e queda de rede falam inglês", async () => {
        setLocale("en-US");
        new FakeServer()["respond"]("GET", "/metrics", apiError(503, "unavailable", "failure"))["install"]();
        await expect(fetchMetrics()).rejects.toThrow(/answered 503 to the metrics request/);
    });

    it("plugin sem resposta usa a frase de reserva em inglês", async () => {
        setLocale("en-US");
        new FakeServer()["respond"]("GET", "/manifests", { status: 200, "body": { items: [{ kind: "eco", situation: "unavailable" }] } })["install"]();

        const [item] = await listPlugins("org_1");
        expect(item?.message).toMatch(/check the program declared in the instance configuration/);
    });

    it("recarga sem o resumo esperado fala inglês", () => {
        setLocale("en-US");
        expect(() => parseReport({})).toThrow(/without the expected summary/);
    });
});
