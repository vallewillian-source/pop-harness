import { defineConfig } from "@playwright/test";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const here = dirname(fileURLToPath(import.meta.url));
const outDir = process.env.POPH_SMOKE_OUT ?? join(here, ".output");
const outputDir = process.env.POPH_SMOKE_PLAYWRIGHT_OUT ?? join(outDir, "test-results");

process.env.POPH_SMOKE_OUT = outDir;

export default defineConfig({
    testDir: join(here, "specs"),
    testMatch: "**/dsk-*.spec.ts",
    timeout: 120_000,
    expect: { timeout: 20_000 },
    fullyParallel: false,
    workers: 1,
    retries: 0,
    forbidOnly: true,
    outputDir,
    reporter: [["list"], [join(here, "harness", "results-reporter.mjs")]],
    use: {
        actionTimeout: 15_000,
        navigationTimeout: 30_000,
        trace: "off",
        video: "off",
    },
});
