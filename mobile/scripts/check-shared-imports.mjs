import { existsSync, readFileSync, readdirSync, statSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const mobileRoot = path.resolve(scriptDir, "..");
const repoRoot = path.resolve(mobileRoot, "..");
const consoleSrc = path.join(repoRoot, "console", "src");

const ALLOWED = new Set([
    "console/src/components/inbox/message/remarkChatDialect.ts",
    "console/src/platform/index.ts",
    "console/src/ui/config.ts",
    "console/src/i18n/index.ts",
    "console/src/i18n/catalog.ts",
    "console/src/i18n/types.ts",
    "console/src/i18n/format.ts",
    "console/src/api/client.ts",
    "console/src/api/assistant.ts",
    "console/src/assistant/snapshot.ts",
    "console/src/components/assistant/threadMemory.ts",
    "console/src/api/events.ts",
    "console/src/api/inbox.ts",
    "console/src/api/internalChat.ts",
    "console/src/api/agents.ts",
    "console/src/api/structure.ts",
    "console/src/api/conversation.ts",
    "console/src/api/agentAvatars.ts",
    "console/src/api/conversationFiles.ts",
    "console/src/api/avatars.ts",
    "console/src/api/contacts.ts",
    "console/src/api/activeContact.ts",
    "console/src/contacts/contactIndex.ts",
    "console/src/contacts/contactFormat.ts",
    "console/src/contacts/contactOrigin.ts",
    "console/src/contacts/useContactList.ts",
    "console/src/contacts/activeContactState.ts",
    "console/src/contacts/useActiveContact.ts",
    "console/src/contacts/phoneInput.ts",
    "console/src/contacts/phoneCountries.ts",
    "console/src/components/emoji/emojiData.ts",
    "console/src/components/emoji/insertAtCursor.ts",
    "console/src/components/inbox/conversationData.ts",
    "console/src/components/inbox/useConversation.ts",
    "console/src/components/internal/internalData.ts",
    "console/src/components/inbox/useDrafts.ts",
    "console/src/components/inbox/useReadMarker.ts",
    "console/src/hooks/useOrgEvents.ts",
    "console/src/hooks/useAttachmentSource.ts",
    "console/src/media/mediaText.ts",
    "console/src/media/audioSession.ts",
    "console/src/media/transcriptState.ts",
    "console/src/hooks/useAvatarSource.ts",
    "console/src/mascot/geometry.ts",
    "console/src/session/access.ts",
    "console/src/session/human.ts",
    "console/src/session/loginMode.ts",
    "console/src/session/organization.ts",
    "console/src/testing/server.ts",
    "console/src/replies/types.ts",
    "console/src/replies/replyTarget.ts",
    "console/src/replies/replySummary.ts",
    "console/src/replies/fixtures.ts",
]);

const FORBIDDEN_SPECIFIERS = ["react-dom", "react-router-dom", "@sofacoding/sofa-ui"];
const GLOBAL_PATTERN = /\b(?:window|document|navigator)\s*[.\[]|\b(?:localStorage|sessionStorage)\b|\bimport\s*\.\s*meta\b/;
const CODE_EXTENSIONS = [".ts", ".tsx", ".js", ".jsx", ".mts", ".mjs", ".cts", ".cjs"];
const RESOLVE_EXTENSIONS = [".ts", ".tsx", ".js", ".jsx", ".mts", ".mjs", ".cts", ".cjs", ".json"];

const failures = [];

function toRepoPath(filePath) {
    return path.relative(repoRoot, filePath).split(path.sep).join("/");
}

function isForbiddenSpecifier(specifier) {
    if (specifier.endsWith(".css")) {
        return true;
    }
    return FORBIDDEN_SPECIFIERS.some(
        (forbidden) => specifier === forbidden || specifier.startsWith(`${forbidden}/`),
    );
}

function walkFiles(dir, out) {
    for (const entry of readdirSync(dir)) {
        if (entry === "node_modules" || entry.startsWith(".")) {
            continue;
        }
        const full = path.join(dir, entry);
        const stat = statSync(full);
        if (stat.isDirectory()) {
            walkFiles(full, out);
        } else if (CODE_EXTENSIONS.includes(path.extname(entry))) {
            out.push(full);
        }
    }
    return out;
}

function readImports(filePath) {
    const text = readFileSync(filePath, "utf8");
    const lines = text.split("\n");
    const found = [];
    lines.forEach((line, index) => {
        if (/^\s*import\s+type\b/.test(line) || /^\s*export\s+type\b/.test(line)) {
            return;
        }
        const pattern = /(?:\bfrom\s*|\brequire\s*\(\s*|\bimport\s*\(\s*|\bimport\s+)["']([^"']+)["']/g;
        let match = pattern.exec(line);
        while (match !== null) {
            found.push({ specifier: match[1], line: index + 1 });
            match = pattern.exec(line);
        }
    });
    return { text, imports: found };
}

function resolveCandidate(base) {
    if (existsSync(base) && statSync(base).isFile()) {
        return base;
    }
    for (const ext of RESOLVE_EXTENSIONS) {
        if (existsSync(`${base}${ext}`)) {
            return `${base}${ext}`;
        }
    }
    for (const ext of RESOLVE_EXTENSIONS) {
        const indexFile = path.join(base, `index${ext}`);
        if (existsSync(indexFile)) {
            return indexFile;
        }
    }
    return null;
}

function resolveConsoleFile(specifier, fromFile) {
    let base = null;
    if (specifier.startsWith("@console/")) {
        base = path.join(consoleSrc, specifier.slice("@console/".length));
    } else if (specifier.startsWith(".")) {
        base = path.resolve(path.dirname(fromFile), specifier);
    } else {
        return null;
    }
    if (base !== consoleSrc && !base.startsWith(`${consoleSrc}${path.sep}`)) {
        return null;
    }
    return resolveCandidate(base);
}

function isPlatformFile(repoPath) {
    return repoPath.startsWith("console/src/platform/") || repoPath.startsWith("mobile/src/platform/");
}

function isLocaleDataFile(repoPath) {
    return repoPath.startsWith("console/src/i18n/en-US/") || repoPath.startsWith("console/src/i18n/pt-BR/");
}

function checkFileContent(filePath) {
    const repoPath = toRepoPath(filePath);
    const { text, imports } = readImports(filePath);
    for (const entry of imports) {
        if (isForbiddenSpecifier(entry.specifier)) {
            failures.push(`${repoPath}:${entry.line} forbidden import "${entry.specifier}"`);
        }
    }
    if (!isPlatformFile(repoPath) && !isLocaleDataFile(repoPath) && GLOBAL_PATTERN.test(text)) {
        const match = GLOBAL_PATTERN.exec(text);
        failures.push(`${repoPath} browser global "${match[0]}" outside console/src/platform/`);
    }
    return imports;
}

const mobileFiles = [
    ...walkFiles(path.join(mobileRoot, "app"), []),
    ...walkFiles(path.join(mobileRoot, "src"), []),
];

const queue = [];
const queued = new Set();

function enqueueConsole(filePath) {
    const repoPath = toRepoPath(filePath);
    const allowedLocaleData =
        repoPath.startsWith("console/src/i18n/en-US/") || repoPath.startsWith("console/src/i18n/pt-BR/");
    if (!ALLOWED.has(repoPath) && !allowedLocaleData) {
        failures.push(`${repoPath} shared console file is not in the allow-list`);
        return;
    }
    if (!queued.has(repoPath)) {
        queued.add(repoPath);
        queue.push(filePath);
    }
}

for (const filePath of mobileFiles) {
    const imports = checkFileContent(filePath);
    for (const entry of imports) {
        const resolved = resolveConsoleFile(entry.specifier, filePath);
        if (resolved !== null) {
            enqueueConsole(resolved);
        } else if (entry.specifier.startsWith("@console/") || entry.specifier.startsWith(".")) {
            const base = entry.specifier.startsWith("@console/")
                ? path.join(consoleSrc, entry.specifier.slice("@console/".length))
                : path.resolve(path.dirname(filePath), entry.specifier);
            if (base.startsWith(consoleSrc)) {
                failures.push(`${toRepoPath(filePath)}:${entry.line} unresolvable shared import "${entry.specifier}"`);
            }
        }
    }
}

while (queue.length > 0) {
    const filePath = queue.shift();
    const imports = checkFileContent(filePath);
    for (const entry of imports) {
        const resolved = resolveConsoleFile(entry.specifier, filePath);
        if (resolved !== null) {
            enqueueConsole(resolved);
        } else if (entry.specifier.startsWith("@console/")) {
            failures.push(`${toRepoPath(filePath)}:${entry.line} unresolvable shared import "${entry.specifier}"`);
        }
    }
}

if (failures.length > 0) {
    for (const failure of failures) {
        console.error(`FAIL ${failure}`);
    }
    process.exit(1);
}

console.log(
    `OK: shared-import guard passed (${mobileFiles.length} mobile files scanned, ${queued.size} allowed console file(s) in the shared graph)`,
);
