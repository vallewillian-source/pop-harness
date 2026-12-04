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
        expect(formatUptime(30)).toBe("less than 1 min");
        expect(formatUptime(90)).toBe("1 min");
        expect(formatUptime(5_400)).toBe("1 h and 30 min");
        expect(formatUptime(90_000)).toBe("1 day and 1 h");
        expect(formatUptime(180_000)).toBe("2 days and 2 h");
    });

    it("formats memory in KB, MB and GB", () => {
        expect(formatMemory(2_048)).toBe("2 KB");
        expect(formatMemory(1_048_576 * 167.3)).toBe("167.3 MB");
        expect(formatMemory(1_073_741_824 * 2)).toBe("2 GB");
    });

    it("formats the database schema version", () => {
        expect(formatDatabaseVersion(23)).toBe("schema 23");
        expect(formatDatabaseVersion(0)).toBe("no version stored yet");
    });
});

describe("diagnostics failures", () => {
    it("classifies reload failures", () => {
        const invalid = failureReload(
            new ApiError(400, "invalid", "invalid map", {
                file: "cluster.toml",
                problems: ["line 3"],
            }),
        );
        expect(invalid).toEqual({
            type: "invalid",
            file: "cluster.toml",
            problems: ["line 3"],
        });
        expect(failureReload(new ApiError(403, "forbidden", "no permission"))).toEqual({
            type: "forbidden",
        });
        expect(failureReload(new ApiError(0, "rede", "offline"))).toEqual({
            type: "offline",
        });
    });

    it("translates plugin and generic failures", () => {
        expect(pluginFailure(new ApiError(404, "not_found", "x"))).toContain("no");
        expect(messageFailure(new ApiError(0, "network", "x"), "the server")).toContain(
            "instance",
        );
        expect(messageFailure(new Error("x"), "the server")).toContain("Something");
    });
});
