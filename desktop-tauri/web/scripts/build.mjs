import { build } from "esbuild";
import { mkdir, readFile, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

const webRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const desktopTauriRoot = path.resolve(webRoot, "..");
const entryPoint = path.join(webRoot, "src", "init.ts");
const outfile = path.join(desktopTauriRoot, "app", "gen", "bridge-init.js");

async function bundleToText() {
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
    return output.text
        .split("\n")
        .filter((line) => !/^ {2}\/\/ \S+$/.test(line))
        .join("\n");
}

async function main() {
    const check = process.argv.includes("--check");
    const text = await bundleToText();
    if (check) {
        let committed;
        try {
            committed = await readFile(outfile, "utf8");
        } catch {
            console.error("bridge-init.js is missing; regenerate it with: node desktop-tauri/web/scripts/build.mjs");
            process.exit(1);
        }
        if (committed !== text) {
            console.error("bridge-init.js is out of date; regenerate it with: node desktop-tauri/web/scripts/build.mjs");
            process.exit(1);
        }
        console.log("OK: desktop-tauri/app/gen/bridge-init.js is up to date");
        return;
    }
    await mkdir(path.dirname(outfile), { recursive: true });
    await writeFile(outfile, text, "utf8");
    console.log(`wrote ${outfile}`);
}

await main();
