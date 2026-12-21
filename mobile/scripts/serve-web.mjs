import { createReadStream, existsSync, statSync } from "node:fs";
import http from "node:http";
import https from "node:https";
import path from "node:path";
import { fileURLToPath } from "node:url";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const mobileRoot = path.resolve(scriptDir, "..");

const API_PREFIXES = ["/admin", "/v1", "/res", "/healthz", "/brand-local"];

const CONTENT_TYPES = {
    ".html": "text/html; charset=utf-8",
    ".js": "text/javascript; charset=utf-8",
    ".mjs": "text/javascript; charset=utf-8",
    ".css": "text/css; charset=utf-8",
    ".json": "application/json; charset=utf-8",
    ".map": "application/json; charset=utf-8",
    ".txt": "text/plain; charset=utf-8",
    ".png": "image/png",
    ".jpg": "image/jpeg",
    ".jpeg": "image/jpeg",
    ".svg": "image/svg+xml",
    ".ico": "image/x-icon",
    ".woff": "font/woff",
    ".woff2": "font/woff2",
    ".ttf": "font/ttf",
};

function parseArgs(argv) {
    const options = {
        dist: path.join(mobileRoot, "dist"),
        metro: null,
        target: null,
        host: "127.0.0.1",
        port: 8082,
    };
    for (let index = 0; index < argv.length; index += 1) {
        const arg = argv[index];
        const next = argv[index + 1];
        if (arg === "--dist" && next) {
            options.dist = path.resolve(next);
            index += 1;
        } else if (arg === "--metro" && next) {
            options.metro = next;
            index += 1;
        } else if (arg === "--target" && next) {
            options.target = next;
            index += 1;
        } else if (arg === "--host" && next) {
            options.host = next;
            index += 1;
        } else if (arg === "--port" && next) {
            options.port = Number.parseInt(next, 10);
            index += 1;
        } else {
            console.error(`unknown or incomplete argument: ${arg}`);
            process.exit(2);
        }
    }
    return options;
}

const options = parseArgs(process.argv.slice(2));

function isApiPath(pathname) {
    if (API_PREFIXES.some((prefix) => pathname === prefix || pathname.startsWith(`${prefix}/`))) {
        return true;
    }
    return pathname.startsWith("/_") && !pathname.startsWith("/_expo/");
}

function proxyTo(upstream, req, res) {
    let target;
    try {
        target = new URL(upstream);
    } catch {
        res.writeHead(502, { "content-type": "text/plain; charset=utf-8" });
        res.end("bad gateway\n");
        return;
    }
    const transport = target.protocol === "https:" ? https : http;
    const upstreamReq = transport.request(
        {
            protocol: target.protocol,
            hostname: target.hostname,
            port: target.port || (target.protocol === "https:" ? 443 : 80),
            method: req.method,
            path: `${target.pathname === "/" ? "" : target.pathname}${req.url}`,
            headers: { ...req.headers, host: target.host },
        },
        (upstreamRes) => {
            const headers = { ...upstreamRes.headers };
            delete headers.connection;
            res.writeHead(upstreamRes.statusCode ?? 502, headers);
            upstreamRes.pipe(res);
        },
    );
    upstreamReq.on("error", () => {
        if (!res.headersSent) {
            res.writeHead(502, { "content-type": "text/plain; charset=utf-8" });
        }
        res.end("bad gateway\n");
    });
    req.pipe(upstreamReq);
}

function sendFile(res, filePath) {
    const ext = path.extname(filePath).toLowerCase();
    const stat = statSync(filePath);
    res.writeHead(200, {
        "content-type": CONTENT_TYPES[ext] ?? "application/octet-stream",
        "content-length": String(stat.size),
    });
    createReadStream(filePath).pipe(res);
}

function serveStatic(req, res, pathname) {
    const decoded = decodeURIComponent(pathname);
    const candidate = path.resolve(options.dist, `.${decoded}`);
    if (!candidate.startsWith(options.dist)) {
        res.writeHead(403, { "content-type": "text/plain; charset=utf-8" });
        res.end("forbidden\n");
        return;
    }
    if (existsSync(candidate) && statSync(candidate).isFile()) {
        sendFile(res, candidate);
        return;
    }
    if (existsSync(candidate) && statSync(candidate).isDirectory()) {
        const indexFile = path.join(candidate, "index.html");
        if (existsSync(indexFile)) {
            sendFile(res, indexFile);
            return;
        }
    }
    if (path.extname(candidate) !== "") {
        res.writeHead(404, { "content-type": "text/plain; charset=utf-8" });
        res.end("not found\n");
        return;
    }
    const indexFile = path.join(options.dist, "index.html");
    if (existsSync(indexFile)) {
        sendFile(res, indexFile);
        return;
    }
    res.writeHead(404, { "content-type": "text/plain; charset=utf-8" });
    res.end("not found\n");
}

const server = http.createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://127.0.0.1");
    if (isApiPath(url.pathname)) {
        if (options.target) {
            proxyTo(options.target, req, res);
        } else {
            res.writeHead(502, { "content-type": "text/plain; charset=utf-8" });
            res.end("bad gateway\n");
        }
        return;
    }
    if (options.metro) {
        proxyTo(options.metro, req, res);
        return;
    }
    serveStatic(req, res, url.pathname);
});

server.listen(options.port, options.host, () => {
    const mode = options.metro ? `metro ${options.metro}` : `dist ${options.dist}`;
    console.log(`mobile web serving ${mode} on http://${options.host}:${options.port} (target ${options.target ?? "none"})`);
});
