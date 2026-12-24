import { spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";
import { modelCacheDir, modelReady } from "./harness/model";
import { startHarness, type Harness } from "./harness/poph";
import { startEvolutionSink, type EvolutionSink } from "./stubs/evolution";
import { createIdentity, type Identity } from "./stubs/identity";
import { startLlmStub, type LlmStub } from "./stubs/llm";
import { startPushSink, type PushSink } from "./stubs/push";
import { startTranscriptionStub, type TranscriptionStub } from "./stubs/transcription";
import {
    e2eOutDir,
    sha256File,
    startEvolutionProxy,
    startRuntimeBridge,
    writeRunJson,
    type BridgeServer,
    type ProxyServer,
} from "./fixtures/bridge";

type StopHolder = { __pophE2eStop?: () => Promise<void> };

function repoRoot(): string {
    return resolve(dirname(fileURLToPath(import.meta.url)), "../..");
}

function gitHeadSha(): string {
    const result = spawnSync("git", ["-C", repoRoot(), "rev-parse", "HEAD"], { encoding: "utf8" });
    const sha = (result.stdout ?? "").trim();
    return sha === "" ? "unknown" : sha;
}

export default async function globalSetup(): Promise<() => Promise<void>> {
    const outDir = e2eOutDir();
    const startedAt = new Date().toISOString();
    const rawBinary = (process.env.POPH_E2E_BINARY ?? "").trim();
    if (rawBinary === "") {
        writeRunJson(outDir, {
            booted: false,
            reason: "POPH_E2E_BINARY is not set",
            outDir,
            startedAt,
        });
        return async () => undefined;
    }
    const binary = resolve(rawBinary);
    let llm: LlmStub | undefined;
    let sink: EvolutionSink | undefined;
    let identity: Identity | undefined;
    let push: PushSink | undefined;
    let transcription: TranscriptionStub | undefined;
    let proxy: ProxyServer | undefined;
    let bridge: BridgeServer | undefined;
    let harness: Harness | undefined;
    let stopPromise: Promise<void> | null = null;

    const stopAll = (): Promise<void> => {
        if (stopPromise !== null) {
            return stopPromise;
        }
        stopPromise = (async () => {
            if (harness !== undefined) {
                await harness.stop().catch(() => undefined);
            }
            if (bridge !== undefined) {
                await bridge.stop().catch(() => undefined);
            }
            if (proxy !== undefined) {
                await proxy.stop().catch(() => undefined);
            }
            if (sink !== undefined) {
                await sink.stop().catch(() => undefined);
            }
            if (push !== undefined) {
                await push.stop().catch(() => undefined);
            }
            if (transcription !== undefined) {
                await transcription.stop().catch(() => undefined);
            }
            if (llm !== undefined) {
                await llm.stop().catch(() => undefined);
            }
        })();
        return stopPromise;
    };

    try {
        llm = await startLlmStub();
        sink = await startEvolutionSink();
        identity = await createIdentity();
        push = await startPushSink();
        transcription = await startTranscriptionStub();
        proxy = await startEvolutionProxy(sink.url, sink.apiKey);
        bridge = await startRuntimeBridge({ sink, identity, onShutdown: stopAll });
        const modelsDir = modelCacheDir();
        const plugins = existsSync(join(dirname(binary), "poph-plugin-eco"));
        harness = await startHarness({
            binary,
            llmUrl: llm.url,
            llmModel: llm.model,
            evolutionUrl: proxy.url,
            jwksFile: identity.jwksFile,
            issuer: identity.issuer,
            audience: identity.audience,
            modelsDir: modelReady(modelsDir) ? modelsDir : null,
            transcriptionUrl: transcription.url,
            assistant: true,
            plugins,
            outDir,
        });
        let binarySha256 = "unknown";
        try {
            binarySha256 = sha256File(binary);
        } catch {
            binarySha256 = "unknown";
        }
        writeRunJson(outDir, {
            booted: true,
            baseUrl: harness.baseUrl,
            globalToken: harness.globalToken,
            dataDir: harness.dataDir,
            logFile: harness.logFile,
            binary,
            binarySha256,
            harnessSha: gitHeadSha(),
            outDir,
            startedAt,
            llm: {
                url: llm.url,
                model: llm.model,
                keyEnv: llm.keyEnv,
                external: (process.env.POPH_E2E_LLM_URL ?? "").trim() !== "",
            },
            sink: { url: sink.url, apiKey: sink.apiKey, proxyUrl: proxy.url },
            identity: {
                issuer: identity.issuer,
                audience: identity.audience,
                jwksFile: identity.jwksFile,
            },
            push: { url: push.url },
            transcription: { url: transcription.url, model: transcription.model, keyEnv: transcription.keyEnv },
            bridgeUrl: bridge.url,
        });
        (globalThis as StopHolder).__pophE2eStop = stopAll;
        return stopAll;
    } catch (error) {
        await stopAll();
        throw error;
    }
}
