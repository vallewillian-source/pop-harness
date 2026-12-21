import { existsSync, readFileSync } from "node:fs";
import { e2eOutDir, runJsonPath } from "../../console/playwright/fixtures/bridge";

type StopHolder = { __pophMobileE2eStop?: () => Promise<void> };

interface RunShape {
    booted?: boolean;
    bridgeUrl?: string;
    mobilePid?: number;
}

export default async function globalTeardown(): Promise<void> {
    const holder = globalThis as StopHolder;
    if (holder.__pophMobileE2eStop !== undefined) {
        await holder.__pophMobileE2eStop().catch(() => undefined);
        return;
    }
    let run: RunShape | null = null;
    try {
        const path = runJsonPath(e2eOutDir());
        if (!existsSync(path)) {
            return;
        }
        run = JSON.parse(readFileSync(path, "utf8")) as RunShape;
    } catch {
        return;
    }
    if (run === null) {
        return;
    }
    if (typeof run.mobilePid === "number") {
        try {
            process.kill(run.mobilePid, "SIGTERM");
        } catch {
            undefined;
        }
    }
    if (run.booted !== true || !run.bridgeUrl) {
        return;
    }
    await fetch(`${run.bridgeUrl.replace(/\/+$/, "")}/__e2e/bridge/shutdown`, {
        method: "POST",
        headers: { "content-type": "application/json" },
        body: JSON.stringify({}),
        signal: AbortSignal.timeout(10_000),
    }).catch(() => undefined);
}
