import { afterEach, describe, expect, it, vi } from "vitest";
import { createModuleAssistant, MODULE_ASSISTANT_TIMEOUT_MS } from "./assistant";

describe("createModuleAssistant", () => {
    afterEach(() => {
        vi.useRealTimers();
    });

    it("resolves the assistant reply text for a present channel", async () => {
        const askPort = vi.fn(async (_prompt: string, _signal?: AbortSignal) => {
            return "the answer";
        });
        const assistant = createModuleAssistant(askPort);
        await expect(assistant.ask("the question")).resolves.toEqual({
            status: "ok",
            text: "the answer",
        });
        expect(askPort).toHaveBeenCalledTimes(1);
        expect(askPort.mock.calls[0]?.[0]).toBe("the question");
        expect(askPort.mock.calls[0]?.[1]).toBeInstanceOf(AbortSignal);
    });

    it("passes the prompt to the channel without trimming it", async () => {
        const askPort = vi.fn(async (_prompt: string, _signal?: AbortSignal) => "reply");
        const assistant = createModuleAssistant(askPort);
        await expect(assistant.ask("  padded question  ")).resolves.toEqual({
            status: "ok",
            text: "reply",
        });
        expect(askPort.mock.calls[0]?.[0]).toBe("  padded question  ");
    });

    it("resolves a typed unavailable result when no channel is supplied", async () => {
        const assistant = createModuleAssistant(undefined);
        await expect(assistant.ask("the question")).resolves.toEqual({
            status: "unavailable",
            reason: "assistant_unavailable",
        });
    });

    it("refuses an empty prompt without calling the channel", async () => {
        const askPort = vi.fn(async () => "reply");
        const assistant = createModuleAssistant(askPort);
        for (const prompt of ["", "   ", "\n\t"]) {
            await expect(assistant.ask(prompt)).resolves.toEqual({
                status: "unavailable",
                reason: "invalid_prompt",
            });
        }
        await expect(
            assistant.ask(42 as unknown as string),
        ).resolves.toEqual({
            status: "unavailable",
            reason: "invalid_prompt",
        });
        expect(askPort).not.toHaveBeenCalled();
    });

    it("refuses an invalid timeout without calling the channel", async () => {
        const askPort = vi.fn(async () => "reply");
        const assistant = createModuleAssistant(askPort);
        for (const timeoutMs of [0, -1, 0 / 0, Number.POSITIVE_INFINITY]) {
            await expect(
                assistant.ask("the question", { timeoutMs }),
            ).resolves.toEqual({
                status: "unavailable",
                reason: "invalid_timeout",
            });
        }
        expect(askPort).not.toHaveBeenCalled();
    });

    it("resolves aborted without calling the channel when the signal already fired", async () => {
        const askPort = vi.fn(async () => "reply");
        const assistant = createModuleAssistant(askPort);
        const controller = new AbortController();
        controller.abort();
        await expect(
            assistant.ask("the question", { signal: controller.signal }),
        ).resolves.toEqual({
            status: "unavailable",
            reason: "aborted",
        });
        expect(askPort).not.toHaveBeenCalled();
    });

    it("resolves aborted when the caller aborts during the turn", async () => {
        const askPort = vi.fn(
            (_prompt: string, signal?: AbortSignal) =>
                new Promise<string>((_resolve, reject) => {
                    signal?.addEventListener(
                        "abort",
                        () => reject(new DOMException("aborted", "AbortError")),
                        { once: true },
                    );
                }),
        );
        const assistant = createModuleAssistant(askPort);
        const controller = new AbortController();
        const pending = assistant.ask("the question", { signal: controller.signal });
        controller.abort();
        await expect(pending).resolves.toEqual({
            status: "unavailable",
            reason: "aborted",
        });
        expect(askPort).toHaveBeenCalledTimes(1);
    });

    it("resolves a typed result instead of rejecting when the channel fails", async () => {
        const askPort = vi.fn(async () => {
            throw new Error("boom");
        });
        const assistant = createModuleAssistant(askPort);
        await expect(assistant.ask("the question")).resolves.toEqual({
            status: "unavailable",
            reason: "assistant_error",
        });
    });

    it("resolves a typed result when the channel throws synchronously", async () => {
        const askPort = vi.fn((() => {
            throw new Error("boom");
        }) as unknown as () => Promise<string>);
        const assistant = createModuleAssistant(askPort);
        await expect(assistant.ask("the question")).resolves.toEqual({
            status: "unavailable",
            reason: "assistant_error",
        });
    });

    it("resolves a typed result when the channel answers a non-text value", async () => {
        const askPort = vi.fn(async () => 42 as unknown as string);
        const assistant = createModuleAssistant(askPort);
        await expect(assistant.ask("the question")).resolves.toEqual({
            status: "unavailable",
            reason: "assistant_error",
        });
    });

    it("times out a channel that never answers and aborts its signal", async () => {
        vi.useFakeTimers();
        let seenSignal: AbortSignal | undefined;
        const askPort = vi.fn((_prompt: string, signal?: AbortSignal) => {
            seenSignal = signal;
            return new Promise<string>(() => undefined);
        });
        const assistant = createModuleAssistant(askPort);
        const pending = assistant.ask("the question", { timeoutMs: 1000 });
        await vi.advanceTimersByTimeAsync(1000);
        await expect(pending).resolves.toEqual({
            status: "unavailable",
            reason: "timeout",
        });
        expect(askPort).toHaveBeenCalledTimes(1);
        expect(seenSignal?.aborted).toBe(true);
    });

    it("bounds the wait by the default timeout", async () => {
        expect(MODULE_ASSISTANT_TIMEOUT_MS).toBe(120_000);
        vi.useFakeTimers();
        const askPort = vi.fn(() => new Promise<string>(() => undefined));
        const assistant = createModuleAssistant(askPort);
        const pending = assistant.ask("the question");
        let settled = false;
        void pending.then(() => {
            settled = true;
        });
        await vi.advanceTimersByTimeAsync(MODULE_ASSISTANT_TIMEOUT_MS - 1);
        expect(settled).toBe(false);
        await vi.advanceTimersByTimeAsync(1);
        await expect(pending).resolves.toEqual({
            status: "unavailable",
            reason: "timeout",
        });
        expect(settled).toBe(true);
    });
});
