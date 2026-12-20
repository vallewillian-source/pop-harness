import { createHash } from "node:crypto";
import {
    appendFileSync,
    copyFileSync,
    existsSync,
    mkdirSync,
    readFileSync,
    readdirSync,
    statSync,
    writeFileSync,
} from "node:fs";
import path from "node:path";
import process from "node:process";

const PLATFORM_ARTIFACTS = {
    linux: [{ suffix: ".AppImage", label: "linux-x86_64.AppImage" }],
    mac: [
        { suffix: ".dmg", label: "macos-arm64.dmg" },
        { suffix: ".zip", label: "macos-arm64.zip" },
    ],
    win: [{ suffix: ".exe", label: "windows-x64-setup.exe" }],
};

function fail(message) {
    console.error(`error: ${message}`);
    process.exit(1);
}

function parseArgs(argv) {
    const options = {};
    for (let index = 0; index < argv.length; index += 1) {
        const token = argv[index];
        if (token === "--version" || token === "--from" || token === "--to" || token === "--platform") {
            const value = argv[index + 1];
            if (value === undefined || value.startsWith("--")) {
                fail(`missing value for ${token}`);
            }
            options[token.slice(2)] = value;
            index += 1;
        } else {
            fail(`unknown argument ${token}`);
        }
    }
    for (const key of ["version", "from", "to", "platform"]) {
        if (typeof options[key] !== "string" || options[key] === "") {
            fail(`missing option --${key}`);
        }
    }
    if (!/^[0-9A-Za-z][0-9A-Za-z.-]*$/.test(options.version)) {
        fail(`invalid version: ${options.version}`);
    }
    if (!Object.hasOwn(PLATFORM_ARTIFACTS, options.platform)) {
        fail(`unknown platform: ${options.platform}`);
    }
    return options;
}

function sha256Of(filePath) {
    return createHash("sha256").update(readFileSync(filePath)).digest("hex");
}

const options = parseArgs(process.argv.slice(2));
if (!existsSync(options.from)) {
    fail(`input directory not found: ${options.from}`);
}
const inputFiles = readdirSync(options.from, { withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => entry.name);

mkdirSync(options.to, { recursive: true });
const collected = [];
for (const spec of PLATFORM_ARTIFACTS[options.platform]) {
    const matches = inputFiles.filter(
        (name) =>
            name.toLowerCase().endsWith(spec.suffix.toLowerCase()) &&
            !name.toLowerCase().endsWith(".blockmap"),
    );
    if (matches.length !== 1) {
        fail(
            `expected exactly one *${spec.suffix} in ${options.from}, found ${matches.length}` +
                (matches.length > 0 ? `: ${matches.join(", ")}` : ""),
        );
    }
    const destinationName = `POP-Harness-Desktop-${options.version}-${spec.label}`;
    const destination = path.join(options.to, destinationName);
    copyFileSync(path.join(options.from, matches[0]), destination);
    const sha256 = sha256Of(destination);
    const bytes = statSync(destination).size;
    collected.push({ destinationName, bytes, sha256 });
}

writeFileSync(
    path.join(options.to, "SHA256SUMS"),
    `${collected.map((item) => `${item.sha256}  ${item.destinationName}`).join("\n")}\n`,
);
writeFileSync(
    path.join(options.to, "SIZES.txt"),
    `${collected.map((item) => `${item.destinationName} ${item.bytes} bytes ${item.sha256}`).join("\n")}\n`,
);
for (const item of collected) {
    console.log(`${item.destinationName} ${item.bytes} bytes ${item.sha256}`);
}
if (process.env.GITHUB_STEP_SUMMARY) {
    const lines = collected.map((item) => `- \`${item.destinationName}\` ${item.bytes} bytes \`${item.sha256}\``);
    appendFileSync(
        process.env.GITHUB_STEP_SUMMARY,
        `### Desktop artifacts ${options.version} (${options.platform})\n\n${lines.join("\n")}\n`,
    );
}
