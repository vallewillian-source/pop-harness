import {
    existsSync,
    lstatSync,
    mkdirSync,
    readFileSync,
    readdirSync,
    realpathSync,
    renameSync,
    writeFileSync,
} from "node:fs";
import { homedir, tmpdir } from "node:os";
import { basename, dirname, join, resolve, sep } from "node:path";

export { FORBIDDEN_PORTS, assertPortAllowed, isPortAllowed } from "./ports";

export const LOCAL_STACK_DIR = join(homedir(), ".cache", "poph-local-stack");
export const LOCAL_STACK_HEALTHZ_URL = "http://127.0.0.1:18491/healthz";

const HEALTHZ_TIMEOUT_MS = 3000;
const MKTEMP_PREFIX = "poph-e2e-";

let isolationWriteCounter = 0;

export interface LocalStackEntry {
    path: string;
    mtimeMs: number;
    size: number;
    directory: boolean;
}

export interface LocalStackSnapshot {
    root: string;
    exists: boolean;
    entries: LocalStackEntry[];
}

export interface HealthzProbe {
    url: string;
    status: number | null;
    error: string | null;
}

export interface IsolationReport {
    localStack: {
        root: string;
        before: LocalStackSnapshot;
        after: LocalStackSnapshot;
        unchanged: boolean;
    };
    healthz18491: {
        before: HealthzProbe;
        after: HealthzProbe;
    };
    updatedAt: string;
}

function canonicalize(path: string): string {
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

function isPathInside(candidate: string, parent: string): boolean {
    const canonicalCandidate = canonicalize(candidate);
    const canonicalParent = canonicalize(parent);
    return (
        canonicalCandidate === canonicalParent ||
        canonicalCandidate.startsWith(`${canonicalParent}${sep}`)
    );
}

export function assertNotLocalStackPath(path: string, label = "path"): void {
    if (isPathInside(path, LOCAL_STACK_DIR)) {
        throw new Error(`refusing ${label} under the local stack cache: ${path}`);
    }
}

export function assertTmpdirAllowed(): string {
    const dir = tmpdir();
    assertNotLocalStackPath(dir, "temporary directory");
    return dir;
}

export function assertDataDirectoryAllowed(path: string): void {
    assertNotLocalStackPath(path, "data directory");
    const canonicalTmp = canonicalize(tmpdir());
    const canonicalPath = canonicalize(path);
    const prefix = `${canonicalTmp}${sep}`;
    if (!canonicalPath.startsWith(prefix)) {
        throw new Error(`refusing data directory outside the temporary directory: ${path}`);
    }
    const firstSegment = canonicalPath.slice(prefix.length).split(sep)[0] ?? "";
    if (!firstSegment.startsWith(MKTEMP_PREFIX)) {
        throw new Error(
            `refusing data directory outside a harness temporary directory: ${path}`,
        );
    }
}

export function snapshotsEqual(left: LocalStackSnapshot, right: LocalStackSnapshot): boolean {
    return JSON.stringify(left.entries) === JSON.stringify(right.entries);
}

function errorCode(error: unknown): string | undefined {
    if (typeof error === "object" && error !== null && "code" in error) {
        const code = (error as { code?: unknown }).code;
        return typeof code === "string" ? code : undefined;
    }
    return undefined;
}

export async function snapshotLocalStack(): Promise<LocalStackSnapshot> {
    const root = LOCAL_STACK_DIR;
    if (!existsSync(root)) {
        return { root, exists: false, entries: [] };
    }
    const entries: LocalStackEntry[] = [];
    const pending: string[] = [root];
    while (pending.length > 0) {
        const current = pending.pop() as string;
        let stat: ReturnType<typeof lstatSync>;
        try {
            stat = lstatSync(current);
        } catch (error) {
            if (errorCode(error) === "ENOENT") {
                continue;
            }
            throw error;
        }
        entries.push({
            path: current,
            mtimeMs: Math.round(stat.mtimeMs),
            size: stat.size,
            directory: stat.isDirectory(),
        });
        if (stat.isDirectory()) {
            let children: string[];
            try {
                children = readdirSync(current).sort();
            } catch (error) {
                if (errorCode(error) === "ENOENT") {
                    continue;
                }
                throw error;
            }
            for (let index = children.length - 1; index >= 0; index -= 1) {
                const child = children[index] as string;
                pending.push(join(current, child));
            }
        }
    }
    entries.sort((a, b) => a.path.localeCompare(b.path));
    return { root, exists: true, entries };
}

export async function probeLocalStackHealthz(): Promise<HealthzProbe> {
    try {
        const response = await fetch(LOCAL_STACK_HEALTHZ_URL, {
            signal: AbortSignal.timeout(HEALTHZ_TIMEOUT_MS),
        });
        await response.text();
        return { url: LOCAL_STACK_HEALTHZ_URL, status: response.status, error: null };
    } catch (error) {
        return {
            url: LOCAL_STACK_HEALTHZ_URL,
            status: null,
            error: error instanceof Error ? error.message : String(error),
        };
    }
}

export function isolationReportPath(outDir: string): string {
    return join(outDir, "isolation.json");
}

function readExistingReport(outDir: string): IsolationReport | null {
    const path = isolationReportPath(outDir);
    if (!existsSync(path)) {
        return null;
    }
    try {
        const parsed = JSON.parse(readFileSync(path, "utf8")) as IsolationReport;
        if (parsed.localStack && parsed.healthz18491) {
            return parsed;
        }
    } catch {
        return null;
    }
    return null;
}

export function writeIsolationReport(
    outDir: string,
    before: LocalStackSnapshot,
    after: LocalStackSnapshot,
    healthBefore: HealthzProbe,
    healthAfter: HealthzProbe,
): IsolationReport {
    assertNotLocalStackPath(outDir, "output directory");
    const existing = readExistingReport(outDir);
    const keptBefore = existing?.localStack.before ?? before;
    const keptHealthBefore = existing?.healthz18491.before ?? healthBefore;
    const report: IsolationReport = {
        localStack: {
            root: LOCAL_STACK_DIR,
            before: keptBefore,
            after,
            unchanged: snapshotsEqual(keptBefore, after),
        },
        healthz18491: {
            before: keptHealthBefore,
            after: healthAfter,
        },
        updatedAt: new Date().toISOString(),
    };
    mkdirSync(outDir, { recursive: true });
    isolationWriteCounter += 1;
    const target = isolationReportPath(outDir);
    const temporary = `${target}.tmp-${process.pid}-${isolationWriteCounter}`;
    writeFileSync(temporary, `${JSON.stringify(report, null, 2)}\n`, { mode: 0o600 });
    renameSync(temporary, target);
    return report;
}
