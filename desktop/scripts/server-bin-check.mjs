#!/usr/bin/env node
import process from "node:process";
import { fileURLToPath } from "node:url";
import path from "node:path";
import { validateServerBinDir } from "../electron-builder.config.mjs";

function main(argv) {
    if (argv.length !== 2) {
        process.stderr.write("usage: server-bin-check.mjs <server-bin-dir> <linux|mac|win>\n");
        return 1;
    }
    const [dir, platform] = argv;
    let binaries;
    try {
        binaries = validateServerBinDir(dir, platform);
    } catch (error) {
        process.stderr.write(`error: ${error.message}\n`);
        return 1;
    }
    for (const binary of binaries) {
        process.stdout.write(`server-binary ${binary.name} format=${binary.format} path=${binary.path}\n`);
    }
    return 0;
}

const invokedPath = process.argv[1] === undefined ? null : path.resolve(process.argv[1]);
if (invokedPath !== null && invokedPath === fileURLToPath(import.meta.url)) {
    process.exitCode = main(process.argv.slice(2));
}
