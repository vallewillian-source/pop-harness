import type {
    ModuleAssistant,
    ModuleAssistantAskFn,
    ModuleAssistantAskOptions,
    ModuleAssistantAskResult,
} from "./contract";

export const MODULE_ASSISTANT_TIMEOUT_MS = 120_000;

const REASON_ASSISTANT_UNAVAILABLE = "assistant_unavailable";
const REASON_INVALID_PROMPT = "invalid_prompt";
const REASON_INVALID_TIMEOUT = "invalid_timeout";
const REASON_ABORTED = "aborted";
const REASON_TIMEOUT = "timeout";
const REASON_ASSISTANT_ERROR = "assistant_error";

function unavailable(reason: string): ModuleAssistantAskResult {
    return { status: "unavailable", reason };
}

export function createModuleAssistant(
    askPort: ModuleAssistantAskFn | undefined,
): ModuleAssistant {
    return {
        async ask(
            prompt: string,
            options?: ModuleAssistantAskOptions,
        ): Promise<ModuleAssistantAskResult> {
            if (typeof askPort !== "function") {
                return unavailable(REASON_ASSISTANT_UNAVAILABLE);
            }
            if (typeof prompt !== "string" || prompt.trim() === "") {
                return unavailable(REASON_INVALID_PROMPT);
            }
            const callerSignal = options?.signal;
            const callerFired = () => callerSignal?.aborted === true;
            if (callerFired()) {
                return unavailable(REASON_ABORTED);
            }
            const requestedTimeout = options?.timeoutMs;
            if (
                requestedTimeout !== undefined &&
                (!Number.isFinite(requestedTimeout) || requestedTimeout <= 0)
            ) {
                return unavailable(REASON_INVALID_TIMEOUT);
            }
            const timeoutMs =
                requestedTimeout === undefined
                    ? MODULE_ASSISTANT_TIMEOUT_MS
                    : Math.ceil(requestedTimeout);
            const controller = new AbortController();
            let timedOut = false;
            let settleAborted: (() => void) | undefined;
            const callerAborted = new Promise<"aborted">((resolve) => {
                settleAborted = () => resolve("aborted");
            });
            const onCallerAbort = () => {
                controller.abort();
                settleAborted?.();
            };
            callerSignal?.addEventListener("abort", onCallerAbort, { once: true });
            let timer: ReturnType<typeof setTimeout> | undefined;
            const elapsed = new Promise<"timeout">((resolve) => {
                timer = setTimeout(() => {
                    timedOut = true;
                    controller.abort();
                    resolve("timeout");
                }, timeoutMs);
            });
            const attempt = (async (): Promise<string> => askPort(prompt, controller.signal))().then(
                (value: unknown) => ({ ok: true as const, value }),
                () => ({ ok: false as const }),
            );
            try {
                const winner = await Promise.race([attempt, elapsed, callerAborted]);
                if (winner === "timeout") return unavailable(REASON_TIMEOUT);
                if (winner === "aborted") return unavailable(REASON_ABORTED);
                if (!winner.ok) {
                    if (timedOut) return unavailable(REASON_TIMEOUT);
                    if (callerFired()) return unavailable(REASON_ABORTED);
                    return unavailable(REASON_ASSISTANT_ERROR);
                }
                if (typeof winner.value !== "string") {
                    return unavailable(REASON_ASSISTANT_ERROR);
                }
                return { status: "ok", text: winner.value };
            } finally {
                if (timer !== undefined) clearTimeout(timer);
                callerSignal?.removeEventListener("abort", onCallerAbort);
            }
        },
    };
}
