import { createServer } from "node:net";

export const DEFAULT_SERVER_PORT = 7480;

export const FAILOVER_PORT_START = 7481;

export const FAILOVER_PORT_END = 7499;

export const FORBIDDEN_PORTS: ReadonlySet<number> = new Set([
    5432, 6379, 8045, 8081, 8098, 8110, 9000, 9001, 5232, 18491, 18493, 18495, 18496, 18795, 18796,
    18797,
]);

export function isAllowedPort(port: number): boolean {
    return Number.isInteger(port) && port >= 1024 && port <= 65535 && !FORBIDDEN_PORTS.has(port);
}

export function candidatePorts(preferredPort?: number | null): number[] {
    const candidates: number[] = [];
    const push = (port: number): void => {
        if (isAllowedPort(port) && !candidates.includes(port)) {
            candidates.push(port);
        }
    };
    if (preferredPort !== null && preferredPort !== undefined) {
        push(preferredPort);
    }
    push(DEFAULT_SERVER_PORT);
    for (let port = FAILOVER_PORT_START; port <= FAILOVER_PORT_END; port += 1) {
        push(port);
    }
    return candidates;
}

export function isPortFree(port: number, host = "127.0.0.1"): Promise<boolean> {
    if (!Number.isInteger(port) || port < 1 || port > 65535) {
        return Promise.resolve(false);
    }
    return new Promise((resolvePromise) => {
        const server = createServer();
        let settled = false;
        const finish = (free: boolean): void => {
            if (settled) {
                return;
            }
            settled = true;
            resolvePromise(free);
        };
        server.once("error", () => finish(false));
        server.listen({ port, host, exclusive: true }, () => {
            server.close((error) => finish(error === undefined || error === null));
        });
    });
}

export type PortProbe = (port: number) => Promise<boolean> | boolean;

export type PortSelectionOptions = {
    preferredPort?: number | null;
    isPortFree?: PortProbe;
};

export type PortSelection =
    | { ok: true; port: number }
    | { ok: false; code: "no_free_port"; message: string };

export async function choosePort(options: PortSelectionOptions = {}): Promise<PortSelection> {
    const probe = options.isPortFree ?? ((port: number) => isPortFree(port));
    for (const port of candidatePorts(options.preferredPort ?? null)) {
        if (await probe(port)) {
            return { ok: true, port };
        }
    }
    return {
        ok: false,
        code: "no_free_port",
        message: `no free port available between ${DEFAULT_SERVER_PORT} and ${FAILOVER_PORT_END}`,
    };
}
