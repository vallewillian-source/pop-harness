import { createServer } from "node:net";

export const FORBIDDEN_PORTS: readonly number[] = [18491, 8098, 8110];
export const OLD_PROOF_PORTS: readonly number[] = [18795, 18796, 18797];

const MIN_PORT = 1024;
const MAX_PORT = 65535;
const ATTEMPTS = 10;

export function isPortAllowed(port: number): boolean {
    return (
        Number.isInteger(port) &&
        port >= MIN_PORT &&
        port <= MAX_PORT &&
        !FORBIDDEN_PORTS.includes(port) &&
        !OLD_PROOF_PORTS.includes(port)
    );
}

export function assertPortAllowed(port: number): void {
    if (!isPortAllowed(port)) {
        throw new Error(
            `refusing port ${port}: forbidden or outside the range ${MIN_PORT}..${MAX_PORT}`,
        );
    }
}

export async function getFreePort(): Promise<number> {
    for (let attempt = 0; attempt < ATTEMPTS; attempt += 1) {
        const port = await bindEphemeralPort();
        if (isPortAllowed(port)) {
            return port;
        }
    }
    throw new Error(`could not find a free port outside the forbidden list ${FORBIDDEN_PORTS.join(", ")}`);
}

function bindEphemeralPort(): Promise<number> {
    return new Promise<number>((resolvePromise, rejectPromise) => {
        const server = createServer();
        server.once("error", rejectPromise);
        server.listen(0, "127.0.0.1", () => {
            const address = server.address();
            if (address === null || typeof address === "string") {
                server.close(() => rejectPromise(new Error("could not read the ephemeral port")));
                return;
            }
            const port = address.port;
            server.close((error) => {
                if (error) {
                    rejectPromise(error);
                    return;
                }
                resolvePromise(port);
            });
        });
    });
}
