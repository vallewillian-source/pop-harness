import { existsSync, readFileSync } from "node:fs";
import { e2eOutDir, runJsonPath } from "./fixtures/bridge";

type StopHolder = { __pophE2eStop?: () => Promise<void> };

interface RunShape {
    booted?: boolean;
    bridgeUrl?: string;
}

export default async function globalTeardown(): Promise<void> {
    const holder = globalThis as StopHolder;
    if (holder.__pophE2eStop !== undefined) {
        await holder.__pophE2eStop().catch(() => undefined);
        return;
    }
    try {
        const path = runJsonPath(e2eOutDir());
        if (!existsSync(path)) {
            return;
        }
        const run = JSON.parse(readFileSync(path, "utf8")) as RunShape;
        if (run.booted !== true || !run.bridgeUrl) {
            return;
        }
        await fetch(`${run.bridgeUrl.replace(/\/+$/, "")}/__e2e/bridge/shutdown`, {
            method: "POST",
            headers: { "content-type": "application/json" },
            body: JSON.stringify({}),
            signal: AbortSignal.timeout(10_000),
        }).catch(() => undefined);
    } catch {
        return;
    }
}
