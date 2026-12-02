import { describe, expect, it } from "vitest";
import { ApiError } from "../../api/client";
import {
    failureReload,
    formatDatabaseVersion,
    formatMemory,
    formatUptime,
    messageFailure,
    pluginFailure,
} from "./diagnosticsData";

describe("diagnostics formatting", () => {
    it("formats uptime in days, hours and minutes", () => {
        expect(formatUptime(30)).toBe("menos de 1 min");
        expect(formatUptime(90)).toBe("1 min");
        expect(formatUptime(5_400)).toBe("1 h e 30 min");
        expect(formatUptime(90_000)).toBe("1 dia e 1 h");
        expect(formatUptime(180_000)).toBe("2 dias e 2 h");
    });

    it("formats memory in KB, MB and GB", () => {
        expect(formatMemory(2_048)).toBe("2 KB");
        expect(formatMemory(1_048_576 * 167.3)).toBe("167,3 MB");
        expect(formatMemory(1_073_741_824 * 2)).toBe("2 GB");
    });

    it("formats the database schema version", () => {
        expect(formatDatabaseVersion(23)).toBe("esquema 23");
        expect(formatDatabaseVersion(0)).toBe("sem versão gravada ainda");
    });
});

describe("diagnostics failures", () => {
    it("classifies reload failures", () => {
        const invalid = failureReload(
            new ApiError(400, "invalid", "mapa inválido", {
                arquivo: "cluster.toml",
                problemas: ["linha 3"],
            }),
        );
        expect(invalid).toEqual({
            type: "invalid",
            file: "cluster.toml",
            problems: ["linha 3"],
        });
        expect(failureReload(new ApiError(403, "forbidden", "sem permissão"))).toEqual({
            type: "forbidden",
        });
        expect(failureReload(new ApiError(0, "rede", "sem conexão"))).toEqual({
            type: "offline",
        });
    });

    it("translates plugin and generic failures", () => {
        expect(pluginFailure(new ApiError(404, "not_found", "x"))).toContain("não");
        expect(messageFailure(new ApiError(0, "rede", "x"), "o servidor")).toContain(
            "instância",
        );
        expect(messageFailure(new Error("x"), "o servidor")).toContain("Algo");
    });
});
