import { defineConfig } from "@playwright/test";
import { join } from "node:path";

const e2eOut = process.env.POPH_E2E_OUT;
const outputRoot = e2eOut ?? join(process.cwd(), "playwright", ".output");
const workersFromEnv = Number.parseInt(process.env.POPH_E2E_WORKERS ?? "", 10);
const bundled = process.env.POPH_E2E_BROWSER === "bundled";

export default defineConfig({
    testDir: "specs",
    testMatch: "**/*.spec.ts",
    retries: 0,
    workers: Number.isFinite(workersFromEnv) && workersFromEnv > 0 ? workersFromEnv : 3,
    fullyParallel: false,
    outputDir: join(outputRoot, "test-results"),
    reporter: [
        ["list"],
        ["html", { outputFolder: join(outputRoot, "playwright-report"), open: "never" }],
        ["json", { outputFile: join(outputRoot, "results.json") }],
    ],
    use: {
        ...(bundled ? {} : { channel: "chrome" }),
        trace: "retain-on-failure",
        video: "retain-on-failure",
        locale: "en-US",
    },
    projects: [
        {
            name: "desktop-light",
            use: {
                viewport: { width: 1440, height: 900 },
                colorScheme: "light",
            },
        },
        {
            name: "desktop-dark",
            grep: /@matrix/,
            use: {
                viewport: { width: 1440, height: 900 },
                colorScheme: "dark",
            },
        },
        {
            name: "mobile-light",
            grep: /@matrix/,
            use: {
                viewport: { width: 390, height: 844 },
                colorScheme: "light",
                isMobile: true,
                hasTouch: true,
            },
        },
        {
            name: "mobile-dark",
            grep: /@matrix/,
            use: {
                viewport: { width: 390, height: 844 },
                colorScheme: "dark",
                isMobile: true,
                hasTouch: true,
            },
        },
    ],
});
