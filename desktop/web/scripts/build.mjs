import { build } from "esbuild";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const desktopRoot = path.resolve(webRoot, "..");
const originsPath = path.join(desktopRoot, "local-origins.json");
const entryPoint = path.join(webRoot, "src", "init.ts");
const outfile = path.join(desktopRoot, "app", "gen", "bridge-init.js");

async function loadOrigins() {
    const origins = JSON.parse(await readFile(originsPath, "utf8"));
    for (const key of ["tauri", "windows"]) {
        if (typeof origins[key] !== "string" || origins[key].length === 0) {
            throw new Error(`local-origins.json is missing ${key}`);
        }
    }
    if (origins.tauri === origins.windows) {
        throw new Error("local-origins.json must list distinct local origins");
    }
    return origins;
}

async function bundleToText(origins) {
    const result = await build({
        entryPoints: [entryPoint],
        bundle: true,
        format: "iife",
        platform: "browser",
        target: "es2022",
        write: false,
        logLevel: "silent",
    });
    const output = result.outputFiles[0];
    if (output === undefined) {
        throw new Error("esbuild produced no output for the bridge init script");
    }
    const text = output.text
        .split("\n")
        .filter((line) => !/^ {2}\/\/ \S+$/.test(line))
        .join("\n");
    for (const key of ["tauri", "windows"]) {
        if (!text.includes(JSON.stringify(origins[key]))) {
            throw new Error(`bridge bundle is missing the ${key} local origin`);
        }
    }
    return text;
}

async function main() {
    const check = process.argv.includes("--check");
    const origins = await loadOrigins();
    const text = await bundleToText(origins);
    if (check) {
        let committed;
        try {
            committed = await readFile(outfile, "utf8");
        } catch {
            console.error("bridge-init.js is missing; regenerate it with: node desktop/web/scripts/build.mjs");
            process.exit(1);
        }
        if (committed !== text) {
            console.error("bridge-init.js is out of date; regenerate it with: node desktop/web/scripts/build.mjs");
            process.exit(1);
        }
        console.log("OK: desktop/app/gen/bridge-init.js is up to date");
        return;
    }
    await mkdir(path.dirname(outfile), { recursive: true });
    await writeFile(outfile, text, "utf8");
    console.log(`wrote ${outfile}`);
}

await main();
