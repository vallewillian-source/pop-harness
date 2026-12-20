import { createServer } from "node:net";
import { describe, expect, it } from "vitest";
import {
    DEFAULT_SERVER_PORT,
    FAILOVER_PORT_END,
    FAILOVER_PORT_START,
    FORBIDDEN_PORTS,
    candidatePorts,
    choosePort,
    isAllowedPort,
    isPortFree,
} from "./port.js";

describe("port rules", () => {
    const notANumber = Number("not-a-number");

    it("keeps the default and failover range", () => {
        expect(DEFAULT_SERVER_PORT).toBe(7480);
        expect(FAILOVER_PORT_START).toBe(7481);
        expect(FAILOVER_PORT_END).toBe(7499);
    });

    it("refuses the forbidden local stack ports", () => {
        for (const port of [
            8098, 8110, 18491, 18493, 18495, 18496, 18795, 18796, 18797, 5232, 8081, 8045, 9000,
            9001, 5432, 6379,
        ]) {
            expect(FORBIDDEN_PORTS.has(port)).toBe(true);
            expect(isAllowedPort(port)).toBe(false);
        }
    });

    it("accepts integer ports in the allowed range", () => {
        expect(isAllowedPort(7480)).toBe(true);
        expect(isAllowedPort(7481)).toBe(true);
        expect(isAllowedPort(7499)).toBe(true);
        expect(isAllowedPort(1024)).toBe(true);
        expect(isAllowedPort(65535)).toBe(true);
        expect(isAllowedPort(1023)).toBe(false);
        expect(isAllowedPort(65536)).toBe(false);
        expect(isAllowedPort(7480.5)).toBe(false);
        expect(isAllowedPort(notANumber)).toBe(false);
    });

    it("orders candidates with the preferred port first, then the default range", () => {
        expect(candidatePorts()).toEqual([
            7480, 7481, 7482, 7483, 7484, 7485, 7486, 7487, 7488, 7489, 7490, 7491, 7492, 7493,
            7494, 7495, 7496, 7497, 7498, 7499,
        ]);
        expect(candidatePorts(7485)).toEqual([
            7485, 7480, 7481, 7482, 7483, 7484, 7486, 7487, 7488, 7489, 7490, 7491, 7492, 7493,
            7494, 7495, 7496, 7497, 7498, 7499,
        ]);
    });

    it("never includes a forbidden port as a candidate", () => {
        expect(candidatePorts(18491)).not.toContain(18491);
        expect(candidatePorts(18491)[0]).toBe(7480);
        const candidates = candidatePorts();
        for (const port of FORBIDDEN_PORTS) {
            expect(candidates).not.toContain(port);
        }
    });
});

describe("choosePort", () => {
    it("picks 7480 when it is free", async () => {
        await expect(choosePort({ isPortFree: () => true })).resolves.toEqual({ ok: true, port: 7480 });
    });

    it("picks the first free port in 7481..7499 when 7480 is busy", async () => {
        const busy = new Set([7480, 7481, 7482]);
        const result = await choosePort({ isPortFree: (port) => !busy.has(port) });
        expect(result).toEqual({ ok: true, port: 7483 });
    });

    it("keeps a preferred port when it is free", async () => {
        const probes: number[] = [];
        const result = await choosePort({
            preferredPort: 7490,
            isPortFree: (port) => {
                probes.push(port);
                return true;
            },
        });
        expect(result).toEqual({ ok: true, port: 7490 });
        expect(probes).toEqual([7490]);
    });

    it("falls back to the default range when the preferred port is busy", async () => {
        const result = await choosePort({
            preferredPort: 7490,
            isPortFree: (port) => port !== 7490,
        });
        expect(result).toEqual({ ok: true, port: 7480 });
    });

    it("skips a forbidden preferred port", async () => {
        const probes: number[] = [];
        const result = await choosePort({
            preferredPort: 18491,
            isPortFree: (port) => {
                probes.push(port);
                return true;
            },
        });
        expect(result).toEqual({ ok: true, port: 7480 });
        expect(probes).toEqual([7480]);
    });

    it("reports no_free_port when the whole range is busy", async () => {
        const result = await choosePort({ isPortFree: () => false });
        expect(result).toEqual({
            ok: false,
            code: "no_free_port",
            message: "no free port available between 7480 and 7499",
        });
    });
});

describe("isPortFree", () => {
    it("detects a bound loopback port and a released one", async () => {
        const server = createServer();
        const port = await new Promise<number>((resolvePromise, rejectPromise) => {
            server.once("error", rejectPromise);
            server.listen(0, "127.0.0.1", () => {
                const address = server.address();
                if (address === null || typeof address === "string") {
                    rejectPromise(new Error("no port"));
                    return;
                }
                resolvePromise(address.port);
            });
        });
        try {
            await expect(isPortFree(port)).resolves.toBe(false);
        } finally {
            await new Promise<void>((resolvePromise) => {
                server.close(() => resolvePromise());
            });
        }
        await expect(isPortFree(port)).resolves.toBe(true);
    });

    it("refuses invalid port numbers", async () => {
        await expect(isPortFree(0)).resolves.toBe(false);
        await expect(isPortFree(70000)).resolves.toBe(false);
        await expect(isPortFree(7480.5)).resolves.toBe(false);
    });
});
