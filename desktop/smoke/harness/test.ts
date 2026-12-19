import { test as base, expect, type ElectronApplication } from "@playwright/test";

const tracked: ElectronApplication[] = [];

export const test = base.extend<{ cleanupApps: void }>({
    cleanupApps: [
        async ({}, use) => {
            await use(undefined as unknown as void);
            const apps = tracked.splice(0, tracked.length);
            for (const app of apps) {
                try {
                    await app.close();
                } catch {
                    void 0;
                }
            }
        },
        { auto: true },
    ],
});

export { expect };

export function trackApp(app: ElectronApplication): ElectronApplication {
    tracked.push(app);
    return app;
}

export async function closeTrackedApp(app: ElectronApplication): Promise<void> {
    const index = tracked.indexOf(app);
    if (index !== -1) {
        tracked.splice(index, 1);
    }
    try {
        await app.close();
    } catch {
        void 0;
    }
}
