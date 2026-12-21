import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CancelAction, DesktopBridge, Locale, ProbeResult, RetryResult, ServerState } from "../shared/bridge";
import type { ProductProfile } from "../shared/product";
import { OfflinePage } from "./OfflinePage";
import { createTranslator } from "./i18n";

const PRODUCT = "Acme Server";

function profile(overrides: Partial<ProductProfile> = {}): ProductProfile {
    return {
        schema: 1,
        id: "pop-harness",
        appId: "io.github.example.pop-harness",
        productName: PRODUCT,
        executableName: "pop-harness",
        description: "Desktop shell",
        linuxCategory: "Network",
        server: { mode: "prompt" },
        ...overrides,
    };
}

function serverState(overrides: Partial<ServerState> = {}): ServerState {
    return {
        profile: profile(),
        server: "http://127.0.0.1:18491",
        canCancel: false,
        locale: "en-US",
        logoDataUrl: null,
        local: { enabled: false, serverKind: null, origin: null },
        ...overrides,
    };
}

function installBridge(state: ServerState) {
    const getServer = vi.fn(async (): Promise<ServerState> => state);
    const testServer = vi.fn(async (_input: string): Promise<ProbeResult> => ({ ok: true, productName: PRODUCT, loginUrl: "" }));
    const saveServer = vi.fn(async (origin: string) => ({ ok: true as const, origin }));
    const cancel = vi.fn(async (_action?: CancelAction): Promise<void> => undefined);
    const retry = vi.fn(async (): Promise<RetryResult> => ({ ok: true }));
    const locale = vi.fn(async (): Promise<Locale> => state.locale);
    const localState = {
        status: "stopped" as const,
        port: null,
        version: null,
        lastError: null,
        updatedAt: null,
        completedSteps: [],
    };
    const localStep = {
        step: "check" as const,
        ok: false,
        skipped: false,
        cancelled: false,
        output: "",
        error: null,
        state: localState,
    };
    const localStubs = {
        localState: vi.fn(async () => localState),
        localCheck: vi.fn(async () => localStep),
        localRunStep: vi.fn(async () => localStep),
        localCancel: vi.fn(async () => undefined),
        localSettingsGet: vi.fn(async () => ({
            startAtLogin: false,
            keepRunning: false,
            setup: {
                organizationName: null,
                departmentName: null,
                defaultLocale: null,
                llmUrlBase: null,
                llmModel: null,
                installModel: true,
                hasLlmKey: false,
            },
        })),
        localSettingsSet: vi.fn(async () => ({ ok: false as const, code: "invalid_settings" as const })),
        localStart: vi.fn(async () => localState),
        localStop: vi.fn(async () => localState),
        localRestart: vi.fn(async () => localState),
        localRevealToken: vi.fn(async () => ({ ok: false as const, code: "token_unavailable" as const })),
        localOpenFolder: vi.fn(async () => ({ ok: false as const, code: "open_failed" as const })),
        choose: vi.fn(async (_choice: "local" | "remote"): Promise<void> => undefined),
        localTestLlm: vi.fn(async () => ({ ok: false as const, code: "invalid_url" as const })),
        backToChoice: vi.fn(async () => undefined),
    };
    const bridge: DesktopBridge = {
        getServer,
        testServer,
        saveServer,
        cancel,
        retry,
        locale,
        ...localStubs,
    };
    window.desktop = bridge;
    return { getServer, testServer, saveServer, cancel, retry, locale, choose: localStubs.choose };
}

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
    delete window.desktop;
    vi.useRealTimers();
    document.title = "";
    document.documentElement.lang = "en";
});

describe("OfflinePage", () => {
    it("shows the address, hint and initial countdown", async () => {
        installBridge(serverState());
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        expect(screen.getByText("http://127.0.0.1:18491")).not.toBeNull();
        expect(screen.getByText(t("offline.hint"))).not.toBeNull();
        expect(screen.getByText(t("offline.retryIn", { seconds: 10 }))).not.toBeNull();
        expect(screen.getByRole("button", { name: t("offline.retry") })).not.toBeNull();
    });

    it("shows the no saved server message in prompt mode", async () => {
        installBridge(serverState({ server: null }));
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        expect(screen.getByText(t("offline.noSavedServer"))).not.toBeNull();
    });

    it("shows the fixed server url when the bridge has no saved server", async () => {
        installBridge(
            serverState({
                server: null,
                profile: profile({ server: { mode: "fixed", url: "http://127.0.0.1:18491" } }),
            }),
        );
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        expect(screen.getByText("http://127.0.0.1:18491")).not.toBeNull();
    });

    it("counts down and calls retry automatically at zero", async () => {
        vi.useFakeTimers();
        const mocks = installBridge(serverState());
        mocks.retry.mockResolvedValueOnce({ ok: false, code: "unreachable" });
        render(<OfflinePage />);
        await act(async () => {
            await Promise.resolve();
        });
        expect(screen.getByText(t("offline.retryIn", { seconds: 10 }))).not.toBeNull();
        const tick = async (): Promise<void> => {
            await act(async () => {
                await vi.advanceTimersByTimeAsync(1000);
            });
        };
        await tick();
        expect(screen.getByText(t("offline.retryIn", { seconds: 9 }))).not.toBeNull();
        expect(mocks.retry).not.toHaveBeenCalled();
        for (let step = 0; step < 9; step += 1) {
            await tick();
        }
        expect(mocks.retry).toHaveBeenCalledTimes(1);
        await act(async () => {
            await Promise.resolve();
        });
        expect(screen.getByText(t("probe.error.unreachable", { product: PRODUCT }))).not.toBeNull();
        expect(screen.getByText(t("offline.retryIn", { seconds: 10 }))).not.toBeNull();
        for (let step = 0; step < 10; step += 1) {
            await tick();
        }
        expect(mocks.retry).toHaveBeenCalledTimes(2);
    });

    it("retries manually with a busy state and shows the typed error", async () => {
        const mocks = installBridge(serverState());
        let resolveRetry!: (result: RetryResult) => void;
        const pending = new Promise<RetryResult>((resolve) => {
            resolveRetry = resolve;
        });
        mocks.retry.mockReturnValueOnce(pending);
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        fireEvent.click(screen.getByRole("button", { name: t("offline.retry") }));
        const busyButton = (await screen.findByRole("button", { name: t("offline.retrying") })) as HTMLButtonElement;
        expect(busyButton.disabled).toBe(true);
        expect(mocks.retry).toHaveBeenCalledTimes(1);
        await act(async () => {
            resolveRetry({ ok: false, code: "timeout" });
            await pending;
        });
        await screen.findByText(t("probe.error.timeout", { product: PRODUCT }));
        const retryButton = screen.getByRole("button", { name: t("offline.retry") }) as HTMLButtonElement;
        expect(retryButton.disabled).toBe(false);
        expect(screen.getByText(t("offline.retryIn", { seconds: 10 }))).not.toBeNull();
    });

    it("shows an error when retry rejects", async () => {
        const mocks = installBridge(serverState());
        mocks.retry.mockRejectedValueOnce(new Error("ipc failed"));
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        fireEvent.click(screen.getByRole("button", { name: t("offline.retry") }));
        await screen.findByText(t("common.actionFailed"));
        expect((screen.getByRole("button", { name: t("offline.retry") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("offers change server in prompt mode and calls cancel", async () => {
        const mocks = installBridge(serverState());
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        const changeButton = screen.getByRole("button", { name: t("offline.changeServer") });
        fireEvent.click(changeButton);
        await waitFor(() => {
            expect(mocks.cancel).toHaveBeenCalledWith("change_server");
        });
        expect(mocks.cancel).toHaveBeenCalledTimes(1);
    });

    it("hides change server in fixed mode", async () => {
        installBridge(
            serverState({
                profile: profile({ server: { mode: "fixed", url: "http://127.0.0.1:18491" } }),
            }),
        );
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        expect(screen.queryByRole("button", { name: t("offline.changeServer") })).toBeNull();
    });

    it("shows an error when change server rejects", async () => {
        const mocks = installBridge(serverState());
        mocks.cancel.mockRejectedValueOnce(new Error("failed"));
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        fireEvent.click(screen.getByRole("button", { name: t("offline.changeServer") }));
        await screen.findByText(t("common.actionFailed"));
        expect((screen.getByRole("button", { name: t("offline.changeServer") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("shows the local server link only when the server kind is local", async () => {
        installBridge(
            serverState({
                server: null,
                local: { enabled: true, serverKind: "local", origin: "http://127.0.0.1:7480" },
            }),
        );
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        expect(screen.getByRole("button", { name: t("offline.localServer") })).not.toBeNull();
        expect(screen.getByText(t("setup.brand"))).not.toBeNull();
        expect(screen.getByText("http://127.0.0.1:7480")).not.toBeNull();
    });

    it("hides the local server link for remote and unset server kinds", async () => {
        installBridge(
            serverState({
                local: { enabled: true, serverKind: "remote", origin: null },
            }),
        );
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        expect(screen.queryByRole("button", { name: t("offline.localServer") })).toBeNull();
        cleanup();

        installBridge(
            serverState({
                local: { enabled: true, serverKind: null, origin: null },
            }),
        );
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        expect(screen.queryByRole("button", { name: t("offline.localServer") })).toBeNull();
    });

    it("opens the local server page with a busy state", async () => {
        let resolveChoose!: () => void;
        const pending = new Promise<void>((resolve) => {
            resolveChoose = resolve;
        });
        const mocks = installBridge(
            serverState({
                local: { enabled: true, serverKind: "local", origin: "http://127.0.0.1:7480" },
            }),
        );
        mocks.choose.mockReturnValueOnce(pending);
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        const link = screen.getByRole("button", { name: t("offline.localServer") }) as HTMLButtonElement;
        fireEvent.click(link);
        fireEvent.click(link);
        await waitFor(() => {
            expect(mocks.choose).toHaveBeenCalledWith("local");
        });
        expect(mocks.choose).toHaveBeenCalledTimes(1);
        expect((screen.getByRole("button", { name: t("offline.localServer") }) as HTMLButtonElement).disabled).toBe(true);
        expect((screen.getByRole("button", { name: t("offline.retry") }) as HTMLButtonElement).disabled).toBe(true);
        await act(async () => {
            resolveChoose();
            await pending;
        });
        await waitFor(() => {
            expect((screen.getByRole("button", { name: t("offline.localServer") }) as HTMLButtonElement).disabled).toBe(
                false,
            );
        });
    });

    it("shows an error when opening the local server page rejects", async () => {
        const mocks = installBridge(
            serverState({
                local: { enabled: true, serverKind: "local", origin: "http://127.0.0.1:7480" },
            }),
        );
        mocks.choose.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        fireEvent.click(screen.getByRole("button", { name: t("offline.localServer") }));
        await screen.findByText(t("common.actionFailed"));
        expect((screen.getByRole("button", { name: t("offline.localServer") }) as HTMLButtonElement).disabled).toBe(
            false,
        );
    });

    it("shows an error when opening the local server without a bridge", async () => {
        installBridge(
            serverState({
                local: { enabled: true, serverKind: "local", origin: "http://127.0.0.1:7480" },
            }),
        );
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: t("offline.title") });
        delete window.desktop;
        fireEvent.click(screen.getByRole("button", { name: t("offline.localServer") }));
        await screen.findByText(t("common.actionFailed"));
    });

    it("shows the unavailable state when the bridge is missing", async () => {
        render(<OfflinePage />);
        await screen.findByText(t("common.loadError"));
    });

    it("uses the locale from the bridge", async () => {
        installBridge(serverState({ locale: "pt-BR" }));
        render(<OfflinePage />);
        await screen.findByRole("heading", { name: pt("offline.title") });
        expect(screen.getByText(pt("offline.retryIn", { seconds: 10 }))).not.toBeNull();
        await waitFor(() => {
            expect(document.documentElement.lang).toBe("pt-BR");
            expect(document.title).toBe(pt("offline.documentTitle", { product: PRODUCT }));
        });
    });
});
