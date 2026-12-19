import type { ElectronApplication } from "@playwright/test";

export async function simulateNotifierClick(app: ElectronApplication, tag: string): Promise<boolean> {
    return app.evaluate((_electron, targetTag) => {
        const hook = (
            globalThis as unknown as {
                __pophSmokeNotifier?: { click?: (value: string) => boolean };
            }
        ).__pophSmokeNotifier;
        if (hook === undefined || typeof hook.click !== "function") {
            return false;
        }
        return hook.click(targetTag);
    }, tag);
}
