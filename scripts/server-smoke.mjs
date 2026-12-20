import { spawn, spawnSync } from "node:child_process";
import { randomBytes } from "node:crypto";
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:net";
import { tmpdir } from "node:os";
import { dirname, join, resolve } from "node:path";

const FORBIDDEN_PORTS = new Set([
    8098, 8110, 18491, 18493, 18495, 18496, 18795, 18796, 18797, 5232, 8081, 8045, 9000, 9001, 5432,
    6379,
]);
const PLACEHOLDER_TEXT = "Console not compiled in this binary";

function parseArgs(argv) {
    const options = { extractorCheck: false, skipModel: false, modelDir: null };
    for (let index = 0; index < argv.length; index += 1) {
        const token = argv[index];
        if (token === "--extractor-check") {
            options.extractorCheck = true;
        } else if (token === "--skip-model") {
            options.skipModel = true;
        } else if (token === "--poph" || token === "--out" || token === "--model-dir") {
            const value = argv[index + 1];
            if (value === undefined || value.startsWith("--")) {
                throw new Error(`missing value for ${token}`);
            }
            index += 1;
            if (token === "--poph") options.poph = value;
            if (token === "--out") options.out = value;
            if (token === "--model-dir") options.modelDir = value;
        } else {
            throw new Error(`unknown argument ${token}`);
        }
    }
    if (typeof options.poph !== "string" || options.poph === "") {
        throw new Error("missing option --poph");
    }
    if (typeof options.out !== "string" || options.out === "") {
        throw new Error("missing option --out");
    }
    if (options.skipModel && options.modelDir !== null) {
        throw new Error("--skip-model and --model-dir cannot be used together");
    }
    return options;
}

function delay(ms) {
    return new Promise((resolvePromise) => {
        setTimeout(resolvePromise, ms);
    });
}

function secret(prefix) {
    return `${prefix}-${randomBytes(24).toString("hex")}`;
}

function bindEphemeralPort() {
    return new Promise((resolvePromise, rejectPromise) => {
        const server = createServer();
        server.once("error", rejectPromise);
        server.listen(0, "127.0.0.1", () => {
            const address = server.address();
            if (address === null || typeof address === "string") {
                server.close(() => rejectPromise(new Error("could not read the ephemeral port")));
                return;
            }
            const port = address.port;
            server.close((error) => {
                if (error) {
                    rejectPromise(error);
                    return;
                }
                resolvePromise(port);
            });
        });
    });
}

async function getFreePort() {
    for (let attempt = 0; attempt < 20; attempt += 1) {
        const port = await bindEphemeralPort();
        if (Number.isInteger(port) && port >= 1024 && port <= 65535 && !FORBIDDEN_PORTS.has(port)) {
            return port;
        }
    }
    throw new Error("could not reserve an allowed ephemeral port");
}

function buildEnv(root) {
    const home = join(root, "home");
    const env = {
        PATH: process.env.PATH ?? "",
        HOME: home,
        TMPDIR: join(root, "tmp"),
        XDG_CONFIG_HOME: join(home, ".config"),
        XDG_DATA_HOME: join(home, ".local", "share"),
        XDG_CACHE_HOME: join(home, ".cache"),
        LANG: "en_US.UTF-8",
        LC_ALL: "en_US.UTF-8",
        POPH_CIPHER_KEY: secret("smoke-cipher"),
        EVOLUTION_API_KEY: secret("smoke-evolution"),
        POPH_MEDIA_SIGNING_KEY: secret("smoke-media"),
        SMOKE_LLM_KEY: secret("smoke-llm"),
    };
    if (process.platform === "win32") {
        env.TEMP = join(root, "tmp");
        env.TMP = join(root, "tmp");
        for (const name of ["SystemRoot", "windir", "PATHEXT"]) {
            if (typeof process.env[name] === "string") {
                env[name] = process.env[name];
            }
        }
    }
    return env;
}

function buildToml({ port, dataDir, jwksPath, hash, modelDir }) {
    const lines = [
        "[server]",
        'address = "127.0.0.1"',
        `port = ${port}`,
        "",
        "[data]",
        `directory = ${JSON.stringify(dataDir)}`,
    ];
    if (modelDir !== null) {
        lines.push(`models = ${JSON.stringify(modelDir)}`);
    }
    lines.push(
        "",
        "[log]",
        'level = "info"',
        'format = "readable"',
        "",
        "[llm]",
        'provider = "openai_compativel"',
        'url_base = "http://127.0.0.1:9/v1"',
        'key_env = "SMOKE_LLM_KEY"',
        "model_turn_refusal = false",
        'model = "smoke-model"',
        "",
        "[auth]",
        'mode = "token"',
        "pop_auth = false",
        "",
        "[auth.external]",
        'issuer = "https://issuer.invalid"',
        'audience = "smoke"',
        `jwks_file = ${JSON.stringify(jwksPath)}`,
        'org_claim = "org_id"',
        'roles_claim = "roles"',
        'scope_claim = "scope"',
        'name_claim = "name"',
        "clock_skew_seconds = 60",
        "",
        "[auth.external.levels]",
        'viewer = "read"',
        'operator = "write"',
        'manager = "write"',
        'admin = "admin"',
        'owner = "admin"',
        "",
        "[ui]",
        'default_locale = "en-US"',
        "",
        "[media]",
        'backend = "disk"',
        "",
        "[assistant]",
        "enabled = false",
        "",
        "[admin]",
        "global_tokens = [",
        `  { label = "smoke", hash = ${JSON.stringify(hash)} },`,
        "]",
    );
    return `${lines.join("\n")}\n`;
}

function runPoph(binary, args, env, cwd) {
    const result = spawnSync(binary, args, {
        cwd,
        env,
        encoding: "utf8",
        timeout: 60_000,
        maxBuffer: 4 * 1024 * 1024,
    });
    if (result.error) {
        throw result.error;
    }
    return result;
}

function runJsonStep(binary, args, env, cwd, label) {
    const result = runPoph(binary, args, env, cwd);
    let parsed = null;
    try {
        parsed = JSON.parse(result.stdout ?? "");
    } catch {
        parsed = null;
    }
    return { status: result.status, parsed, stderrTail: (result.stderr ?? "").slice(-500) };
}

const CRC_TABLE = (() => {
    const table = new Uint32Array(256);
    for (let n = 0; n < 256; n += 1) {
        let c = n;
        for (let k = 0; k < 8; k += 1) {
            c = (c & 1) !== 0 ? 0xedb88320 ^ (c >>> 1) : c >>> 1;
        }
        table[n] = c >>> 0;
    }
    return table;
})();

function crc32(buffer) {
    let crc = 0xffffffff;
    for (const byte of buffer) {
        crc = CRC_TABLE[(crc ^ byte) & 0xff] ^ (crc >>> 8);
    }
    return (crc ^ 0xffffffff) >>> 0;
}

function buildZip(entries) {
    const chunks = [];
    const central = [];
    let offset = 0;
    for (const entry of entries) {
        const name = Buffer.from(entry.name, "utf8");
        const data = Buffer.from(entry.content, "utf8");
        const crc = crc32(data);
        const local = Buffer.alloc(30);
        local.writeUInt32LE(0x04034b50, 0);
        local.writeUInt16LE(20, 4);
        local.writeUInt16LE(0x0800, 6);
        local.writeUInt16LE(0, 8);
        local.writeUInt32LE(crc, 14);
        local.writeUInt32LE(data.length, 18);
        local.writeUInt32LE(data.length, 22);
        local.writeUInt16LE(name.length, 26);
        local.writeUInt16LE(0, 28);
        chunks.push(local, name, data);
        const header = Buffer.alloc(46);
        header.writeUInt32LE(0x02014b50, 0);
        header.writeUInt16LE(20, 4);
        header.writeUInt16LE(20, 6);
        header.writeUInt16LE(0x0800, 8);
        header.writeUInt32LE(crc, 16);
        header.writeUInt32LE(data.length, 20);
        header.writeUInt32LE(data.length, 24);
        header.writeUInt16LE(name.length, 28);
        header.writeUInt32LE(offset, 42);
        central.push(Buffer.concat([header, name]));
        offset += local.length + name.length + data.length;
    }
    const centralOffset = offset;
    const centralSize = central.reduce((sum, part) => sum + part.length, 0);
    const end = Buffer.alloc(22);
    end.writeUInt32LE(0x06054b50, 0);
    end.writeUInt16LE(entries.length, 8);
    end.writeUInt16LE(entries.length, 10);
    end.writeUInt32LE(centralSize, 12);
    end.writeUInt32LE(centralOffset, 16);
    return Buffer.concat([...chunks, ...central, end]);
}

function buildPdf(text) {
    const stream = `BT /F1 24 Tf 100 700 Td (${text}) Tj ET`;
    const objects = [
        "<< /Type /Catalog /Pages 2 0 R >>",
        "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
        `<< /Length ${Buffer.byteLength(stream)} >>\nstream\n${stream}\nendstream`,
        "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
    ];
    let output = "%PDF-1.4\n";
    const offsets = [];
    objects.forEach((body, index) => {
        offsets.push(Buffer.byteLength(output));
        output += `${index + 1} 0 obj\n${body}\nendobj\n`;
    });
    const xref = Buffer.byteLength(output);
    output += `xref\n0 ${objects.length + 1}\n0000000000 65535 f \n`;
    for (const offset of offsets) {
        output += `${String(offset).padStart(10, "0")} 00000 n \n`;
    }
    output += `trailer\n<< /Size ${objects.length + 1} /Root 1 0 R >>\nstartxref\n${xref}\n%%EOF\n`;
    return Buffer.from(output, "utf8");
}

function buildDocx(text) {
    const documentXml =
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
        '<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">' +
        `<w:body><w:p><w:r><w:t>${text}</w:t></w:r></w:p></w:body></w:document>`;
    const contentTypes =
        '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
        '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">' +
        '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
        '<Default Extension="xml" ContentType="application/xml"/>' +
        '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/>' +
        "</Types>";
    return buildZip([
        { name: "[Content_Types].xml", content: contentTypes },
        { name: "word/document.xml", content: documentXml },
    ]);
}

function runExtractor(extractor, format, bytes, marker) {
    const result = spawnSync(extractor, [format, "20000", "536870912"], {
        input: bytes,
        encoding: "utf8",
        timeout: 30_000,
        maxBuffer: 4 * 1024 * 1024,
    });
    if (result.error) {
        throw result.error;
    }
    const lines = (result.stdout ?? "").trim().split("\n").filter((line) => line.trim() !== "");
    let parsed = null;
    try {
        parsed = JSON.parse(lines[lines.length - 1] ?? "");
    } catch {
        parsed = null;
    }
    const text = parsed !== null && typeof parsed.text === "string" ? parsed.text : "";
    const stderr = (result.stderr ?? "").trim().slice(0, 200);
    return {
        ok: parsed !== null && parsed.ok === true && text.includes(marker),
        characters: text.length,
        excerpt: text.slice(0, 80),
        stderr,
    };
}

function portIsClosed(port) {
    return new Promise((resolvePromise) => {
        const socket = createServer();
        socket.once("error", () => resolvePromise(false));
        socket.listen(port, "127.0.0.1", () => {
            socket.close(() => resolvePromise(true));
        });
        setTimeout(() => {
            socket.close(() => resolvePromise(true));
        }, 2000).unref();
    });
}

async function main() {
    const options = parseArgs(process.argv.slice(2));
    const binary = resolve(options.poph);
    const outDir = resolve(options.out);
    mkdirSync(outDir, { recursive: true });
    const resultsPath = join(outDir, "results.json");
    const logPath = join(outDir, "server.log");
    let modelDir = null;
    if (options.modelDir !== null) {
        modelDir = resolve(options.modelDir);
    }
    const root = mkdtempSync(join(tmpdir(), "poph-smoke-"));
    const pophDir = join(root, "poph");
    const dataDir = join(pophDir, "data");
    const env = buildEnv(root);
    for (const dir of [
        pophDir,
        join(root, "home"),
        join(root, "home", ".config"),
        join(root, "home", ".local", "share"),
        join(root, "home", ".cache"),
        join(root, "tmp"),
        dataDir,
    ]) {
        mkdirSync(dir, { recursive: true, mode: 0o700 });
    }
    const results = {
        ok: false,
        poph: binary,
        platform: process.platform,
        started_at: new Date().toISOString(),
        port: null,
        base_url: null,
        model: { mode: modelDir !== null ? "provided" : "skipped", dir: modelDir },
        checks: {},
        extractor: null,
        shutdown: null,
        error: null,
    };
    let child = null;
    let childExit = null;
    let tokenValue = "";
    const sanitize = (value) => {
        const text = value instanceof Error ? value.message : String(value);
        return tokenValue === "" ? text : text.split(tokenValue).join("[hidden]");
    };
    try {
        if (!existsSync(binary) || !statSync(binary).isFile()) {
            throw new Error(`poph binary not found: ${binary}`);
        }
        if (modelDir !== null && (!existsSync(modelDir) || !statSync(modelDir).isDirectory())) {
            throw new Error(`model directory not found: ${modelDir}`);
        }
        const port = await getFreePort();
        results.port = port;
        results.base_url = `http://127.0.0.1:${port}`;
        const baseUrl = results.base_url;
        const tokenStep = runJsonStep(binary, ["token", "global", "--label", "smoke", "--json"], env, pophDir);
        const tokenKey =
            tokenStep.parsed !== null && typeof tokenStep.parsed === "object"
                ? Object.keys(tokenStep.parsed).find((key) => key.endsWith("_token"))
                : undefined;
        const tokenValueParsed =
            tokenKey !== undefined && tokenStep.parsed !== null ? tokenStep.parsed[tokenKey] : null;
        const hash =
            tokenStep.parsed !== null && typeof tokenStep.parsed === "object"
                ? tokenStep.parsed.hash
                : null;
        if (tokenStep.status !== 0 || typeof tokenValueParsed !== "string" || typeof hash !== "string") {
            throw new Error(`poph token global failed with status ${tokenStep.status}: ${tokenStep.stderrTail}`);
        }
        tokenValue = tokenValueParsed;
        results.checks.token_global = { ok: true };
        const configPath = join(pophDir, "poph.toml");
        const jwksPath = join(pophDir, "jwks.json");
        writeFileSync(jwksPath, '{"keys":[]}\n', { mode: 0o600 });
        writeFileSync(
            configPath,
            buildToml({ port, dataDir, jwksPath, hash, modelDir }),
            { mode: 0o600 },
        );
        const doctor = runJsonStep(binary, ["--config", configPath, "doctor", "--json"], env, pophDir);
        results.checks.doctor = {
            ok: doctor.parsed !== null,
            exit_code: doctor.status,
            stderr_tail: sanitize(doctor.stderrTail),
        };
        if (doctor.parsed === null) {
            throw new Error(`poph doctor did not answer JSON (status ${doctor.status})`);
        }
        const migrate = runJsonStep(binary, ["--config", configPath, "migrate", "--json"], env, pophDir);
        results.checks.migrate = { ok: migrate.status === 0 && migrate.parsed !== null, exit_code: migrate.status };
        if (migrate.status !== 0) {
            throw new Error(`poph migrate failed with status ${migrate.status}: ${sanitize(migrate.stderrTail)}`);
        }
        const org = runJsonStep(
            binary,
            ["--config", configPath, "--offline", "org", "create", "--name", "Smoke", "--slug", "smoke", "--json"],
            env,
            pophDir,
        );
        results.checks.org_create = { ok: org.status === 0, exit_code: org.status };
        if (org.status !== 0) {
            throw new Error(`poph org create failed with status ${org.status}: ${sanitize(org.stderrTail)}`);
        }
        const department = runJsonStep(
            binary,
            [
                "--config",
                configPath,
                "--offline",
                "--org",
                "smoke",
                "department",
                "create",
                "--name",
                "Support",
                "--json",
            ],
            env,
            pophDir,
        );
        results.checks.department_create = { ok: department.status === 0, exit_code: department.status };
        if (department.status !== 0) {
            throw new Error(
                `poph department create failed with status ${department.status}: ${sanitize(department.stderrTail)}`,
            );
        }
        writeFileSync(logPath, "", { mode: 0o600 });
        child = spawn(binary, ["--config", configPath, "serve", "--stop-on-stdin-eof"], {
            cwd: pophDir,
            env,
            stdio: ["pipe", "pipe", "pipe"],
            windowsHide: true,
        });
        childExit = new Promise((resolvePromise) => {
            child.once("exit", (code, signal) => resolvePromise({ code, signal }));
            child.once("error", (error) => resolvePromise({ code: null, signal: null, error: String(error) }));
        });
        const appendLog = (chunk) => {
            try {
                writeFileSync(logPath, sanitize(chunk.toString("utf8")), { flag: "a", mode: 0o600 });
            } catch {
                void 0;
            }
        };
        child.stdout.on("data", appendLog);
        child.stderr.on("data", appendLog);
        let healthy = false;
        const deadline = Date.now() + 25_000;
        let lastError = "no response";
        while (Date.now() < deadline && !healthy) {
            try {
                const health = await fetch(`${baseUrl}/healthz`, { signal: AbortSignal.timeout(1000) });
                await health.text();
                if (health.status === 200) {
                    healthy = true;
                } else {
                    lastError = `healthz status ${health.status}`;
                }
            } catch (error) {
                lastError = error instanceof Error ? error.message : String(error);
            }
            if (!healthy) {
                const exited = await Promise.race([
                    childExit.then(() => true),
                    delay(150).then(() => false),
                ]);
                if (exited) {
                    break;
                }
            }
        }
        if (!healthy) {
            let tail = "";
            try {
                tail = readFileSync(logPath, "utf8").slice(-2000);
            } catch {
                tail = "";
            }
            throw new Error(`server did not become healthy: ${lastError}; log tail: ${sanitize(tail)}`);
        }
        results.checks.healthz = { ok: true, status: 200 };
        const uiResponse = await fetch(`${baseUrl}/admin/v1/ui-config`, { signal: AbortSignal.timeout(5000) });
        const uiText = await uiResponse.text();
        let uiParsed = null;
        try {
            uiParsed = JSON.parse(uiText);
        } catch {
            uiParsed = null;
        }
        const productName =
            uiParsed !== null && typeof uiParsed === "object" ? uiParsed.product_name : null;
        results.checks.ui_config = {
            ok: uiResponse.status === 200 && typeof productName === "string" && productName !== "",
            status: uiResponse.status,
            product_name: typeof productName === "string" ? productName : null,
        };
        if (!results.checks.ui_config.ok) {
            throw new Error(`ui-config without a product_name string (status ${uiResponse.status})`);
        }
        const rootResponse = await fetch(`${baseUrl}/`, { signal: AbortSignal.timeout(5000) });
        const rootText = await rootResponse.text();
        const isPlaceholder = rootText.includes(PLACEHOLDER_TEXT);
        const hasBundle =
            !isPlaceholder && (rootText.includes('id="root"') || rootText.includes("/assets/"));
        results.checks.console = {
            ok: rootResponse.status === 200 && hasBundle,
            status: rootResponse.status,
            placeholder: isPlaceholder,
            bytes: Buffer.byteLength(rootText),
        };
        if (!results.checks.console.ok) {
            throw new Error(`GET / did not serve the Console bundle (status ${rootResponse.status})`);
        }
        if (options.extractorCheck) {
            const extractorName = process.platform === "win32" ? "poph-extractor.exe" : "poph-extractor";
            const extractor = join(dirname(binary), extractorName);
            if (!existsSync(extractor)) {
                results.extractor = { ok: false, path: extractor, error: "extractor not found next to poph" };
                throw new Error(`extractor not found next to poph: ${extractor}`);
            }
            const pdfMarker = "Smoke extractor PDF";
            const docxMarker = "Smoke extractor DOCX";
            const pdf = runExtractor(extractor, "pdf", buildPdf(pdfMarker), pdfMarker);
            const docx = runExtractor(extractor, "docx", buildDocx(docxMarker), docxMarker);
            results.extractor = { ok: pdf.ok && docx.ok, path: extractor, pdf, docx };
            if (!results.extractor.ok) {
                throw new Error(`extractor check failed: ${JSON.stringify({ pdf, docx })}`);
            }
        }
        const shutdownStart = Date.now();
        child.stdin.end();
        const exit = await Promise.race([
            childExit,
            delay(10_000).then(() => null),
        ]);
        const durationMs = Date.now() - shutdownStart;
        if (exit === null) {
            results.shutdown = { ok: false, exit_code: null, duration_ms: durationMs, port_closed: false };
            throw new Error("server did not exit within 10 s after stdin EOF");
        }
        const closed = await portIsClosed(port);
        results.shutdown = {
            ok: exit.code === 0 && closed,
            exit_code: exit.code,
            signal: exit.signal ?? null,
            duration_ms: durationMs,
            port_closed: closed,
        };
        results.checks.stdin_eof_shutdown = { ok: results.shutdown.ok };
        if (exit.code !== 0) {
            throw new Error(`server exited with status ${exit.code} after stdin EOF`);
        }
        if (!closed) {
            throw new Error("server port is still accepting listeners after shutdown");
        }
        results.ok = true;
    } catch (error) {
        results.ok = false;
        results.error = sanitize(error);
        if (child !== null && child.exitCode === null && child.signalCode === null) {
            try {
                child.kill("SIGKILL");
            } catch {
                void 0;
            }
            if (childExit !== null) {
                await Promise.race([childExit, delay(3000)]);
            }
        }
    } finally {
        try {
            writeFileSync(resultsPath, `${JSON.stringify(results, null, 2)}\n`, { mode: 0o600 });
        } catch {
            void 0;
        }
        try {
            rmSync(root, { recursive: true, force: true });
        } catch {
            void 0;
        }
    }
    process.stdout.write(
        `${JSON.stringify({ ok: results.ok, results: resultsPath, port: results.port, shutdown: results.shutdown, error: results.error })}\n`,
    );
    process.exitCode = results.ok ? 0 : 1;
}

await main();




