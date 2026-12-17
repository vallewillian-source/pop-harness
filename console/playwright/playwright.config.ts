import { defineConfig } from "@playwright/test";
import { existsSync, realpathSync } from "node:fs";
import { homedir } from "node:os";
import { basename, dirname, join, resolve, sep } from "node:path";

function canonicalPath(path: string): string {
    const absolute = resolve(path);
    let existing = absolute;
    const remainder: string[] = [];
    while (!existsSync(existing)) {
        const parent = dirname(existing);
        if (parent === existing) {
            break;
        }
        remainder.unshift(basename(existing));
        existing = parent;
    }
    let realExisting = existing;
    try {
        realExisting = realpathSync(existing);
    } catch {
        realExisting = existing;
    }
    return remainder.length === 0 ? realExisting : join(realExisting, ...remainder);
}

const localStackDir = canonicalPath(join(homedir(), ".cache", "poph-local-stack"));
const e2eOut = process.env.POPH_E2E_OUT;
const outputRoot = e2eOut ?? join(process.cwd(), "playwright", ".output");
const canonicalOutputRoot = canonicalPath(outputRoot);
if (
    canonicalOutputRoot === localStackDir ||
    canonicalOutputRoot.startsWith(`${localStackDir}${sep}`)
) {
    throw new Error(`refusing Playwright output under the local stack cache: ${outputRoot}`);
}
const workersFromEnv = Number.parseInt(process.env.POPH_E2E_WORKERS ?? "", 10);
const bundled = process.env.POPH_E2E_BROWSER === "bundled";

export default defineConfig({
    globalSetup: "./global-setup.ts",
    globalTeardown: "./global-teardown.ts",
    timeout: 300_000,
    testDir: "specs",
    testMatch: "**/*.spec.ts",
    retries: 0,
    workers: Number.isFinite(workersFromEnv) && workersFromEnv > 0 ? workersFromEnv : 3,
    fullyParallel: false,
    outputDir: join(canonicalOutputRoot, "test-results"),
    reporter: [
        ["list"],
        ["html", { outputFolder: join(canonicalOutputRoot, "playwright-report"), open: "never" }],
        ["json", { outputFile: join(canonicalOutputRoot, "results.json") }],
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
