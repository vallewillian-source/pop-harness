import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type {
    LocalServerState,
    LocalSettingsSetResult,
    LocalSettingsSnapshot,
    LocalTokenResult,
} from "../../shared/bridge";
import { createTranslator } from "../i18n";
import { LocalServerPage } from "./LocalServerPage";
import { MASKED_TOKEN } from "./TokenCard";
import {
    installBridge,
    installClipboard,
    localServerState,
    removeClipboard,
    runningState,
    settingsSnapshot,
    TEST_TOKEN,
    type BridgeOptions,
} from "./test-support";

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
    delete window.desktop;
    removeClipboard();
    vi.useRealTimers();
});

function renderPage(
    options: {
        local?: LocalServerState;
        settings?: LocalSettingsSnapshot;
        bridge?: BridgeOptions;
        locale?: "en-US" | "pt-BR";
        fallbackOrigin?: string | null;
    } = {},
) {
    const local = options.local ?? runningState();
    const settings = options.settings ?? settingsSnapshot();
    const mocks = installBridge({
        localState: local,
        settings,
        ...(options.bridge ?? {}),
    });
    const translator = createTranslator(options.locale ?? "en-US");
    render(
        <LocalServerPage
            t={translator}
            fallbackOrigin={options.fallbackOrigin === undefined ? "http://127.0.0.1:7480" : options.fallbackOrigin}
            initialLocal={local}
            initialSettings={settings}
        />,
    );
    return { mocks, t: translator, local, settings };
}

function tokenValue(): string {
    const node = document.querySelector(".local-token__value");
    return node?.textContent ?? "";
}

describe("LocalServerPage status states", () => {
    it("renders the running state with address, version, fields, toggles and actions", () => {
        renderPage();
        expect(screen.getByRole("heading", { level: 1, name: t("local.title") })).not.toBeNull();
        expect(screen.getByText(t("local.eyebrow"))).not.toBeNull();
        expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        expect(screen.getByText("http://127.0.0.1:7480")).not.toBeNull();
        expect(screen.getByText("v0.3.0")).not.toBeNull();
        expect(screen.getByText(t("local.address"))).not.toBeNull();
        expect(screen.getByText(t("local.version"))).not.toBeNull();
        expect(screen.getByRole("button", { name: t("local.restart") })).not.toBeNull();
        expect(screen.getByRole("button", { name: t("local.stop") })).not.toBeNull();
        expect(screen.queryByRole("button", { name: t("local.start") })).toBeNull();
        expect(
            (screen.getByLabelText(t("ai.baseUrlLabel")) as HTMLInputElement).value,
        ).toBe("https://api.openai.com/v1");
        expect((screen.getByLabelText(t("ai.modelLabel")) as HTMLInputElement).value).toBe("gpt-4.1-mini");
        const key = screen.getByLabelText(t("ai.apiKeyLabel")) as HTMLInputElement;
        expect(key.value).toBe("");
        expect(key.placeholder).toBe(MASKED_TOKEN);
        const startLogin = screen.getByRole("switch", { name: t("local.prefs.startLogin") }) as HTMLButtonElement;
        const keepRunning = screen.getByRole("switch", { name: t("local.prefs.keepRunning") }) as HTMLButtonElement;
        expect(startLogin.getAttribute("aria-checked")).toBe("true");
        expect(keepRunning.getAttribute("aria-checked")).toBe("true");
        expect(screen.getByRole("button", { name: t("local.folders.data") })).not.toBeNull();
        expect(screen.getByRole("button", { name: t("local.folders.logs") })).not.toBeNull();
        expect(tokenValue()).toBe(MASKED_TOKEN);
        expect(screen.queryByText(t("local.token.warning"))).toBeNull();
    });

    it("normalizes a version line that includes the binary name", () => {
        renderPage({ local: { ...runningState(), version: "poph 0.3.0" } });
        expect(screen.getByText("v0.3.0")).not.toBeNull();
    });

    it("renders the stopped state with Start only", () => {
        renderPage({ local: localServerState({ status: "stopped", port: 7480, version: "0.3.0" }) });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.stopped"));
        expect(screen.getByRole("button", { name: t("local.start") })).not.toBeNull();
        expect(screen.queryByRole("button", { name: t("local.restart") })).toBeNull();
        expect(screen.queryByRole("button", { name: t("local.stop") })).toBeNull();
    });

    it("renders the starting state with a disabled busy action", () => {
        renderPage({ local: localServerState({ status: "starting", port: 7480, version: "0.3.0" }) });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.starting"));
        const busy = screen.getByRole("button", { name: t("local.status.starting") }) as HTMLButtonElement;
        expect(busy.disabled).toBe(true);
        expect(screen.queryByRole("button", { name: t("local.start") })).toBeNull();
        expect(screen.queryByRole("button", { name: t("local.stop") })).toBeNull();
        expect(screen.queryByRole("button", { name: t("local.restart") })).toBeNull();
    });

    it("renders the restarting state with a disabled busy action", () => {
        renderPage({ local: localServerState({ status: "restarting", port: 7480, version: "0.3.0" }) });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.restarting"));
        const busy = screen.getByRole("button", { name: t("local.status.restarting") }) as HTMLButtonElement;
        expect(busy.disabled).toBe(true);
    });

    it("renders the failed state with the error banner and Start", () => {
        renderPage({
            local: localServerState({
                status: "failed",
                port: 7480,
                version: "0.3.0",
                lastError: "port 7480 is already in use",
            }),
        });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.failed"));
        const alert = screen.getByRole("alert");
        expect(alert.textContent).toBe(t("local.failedBanner", { error: "port 7480 is already in use" }));
        expect(screen.getByRole("button", { name: t("local.start") })).not.toBeNull();
    });

    it("falls back to the status text when the failure has no detail", () => {
        renderPage({ local: localServerState({ status: "failed", port: 7480, lastError: null }) });
        expect(screen.getByRole("alert").textContent).toBe(t("local.status.failed"));
    });

    it("falls back to the origin and a dash when port and version are unknown", () => {
        renderPage({
            local: localServerState({ status: "stopped", port: null, version: null }),
            fallbackOrigin: "http://127.0.0.1:7490",
        });
        expect(screen.getByText("http://127.0.0.1:7490")).not.toBeNull();
        expect(screen.getByText("—")).not.toBeNull();
    });

    it("renders Portuguese copy from the catalogue", () => {
        renderPage({ locale: "pt-BR" });
        expect(screen.getByRole("heading", { level: 1, name: pt("local.title") })).not.toBeNull();
        expect(screen.getByRole("status").textContent).toBe(pt("local.status.running"));
        expect(screen.getByRole("button", { name: pt("local.stop") })).not.toBeNull();
    });
});

describe("LocalServerPage server actions", () => {
    it("starts the server with a busy state and prevents double submission", async () => {
        let resolveStart!: (state: LocalServerState) => void;
        const pending = new Promise<LocalServerState>((resolve) => {
            resolveStart = resolve;
        });
        const { mocks } = renderPage({ local: localServerState({ status: "stopped", port: 7480, version: "0.3.0" }) });
        mocks.localStart.mockReturnValueOnce(pending);
        const start = screen.getByRole("button", { name: t("local.start") }) as HTMLButtonElement;
        fireEvent.click(start);
        fireEvent.click(start);
        expect(mocks.localStart).toHaveBeenCalledTimes(1);
        const busy = (await screen.findByRole("button", { name: t("local.status.starting") })) as HTMLButtonElement;
        expect(busy.disabled).toBe(true);
        expect(screen.getByRole("status").textContent).toBe(t("local.status.starting"));
        await act(async () => {
            resolveStart(runningState());
            await pending;
        });
        await waitFor(() => {
            expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        });
        expect(screen.getByRole("button", { name: t("local.restart") })).not.toBeNull();
        expect(mocks.localStart).toHaveBeenCalledTimes(1);
    });

    it("stops the server and shows the stopped state", async () => {
        let resolveStop!: (state: LocalServerState) => void;
        const pending = new Promise<LocalServerState>((resolve) => {
            resolveStop = resolve;
        });
        const { mocks } = renderPage();
        mocks.localStop.mockReturnValueOnce(pending);
        fireEvent.click(screen.getByRole("button", { name: t("local.stop") }));
        expect(mocks.localStop).toHaveBeenCalledTimes(1);
        expect((screen.getByRole("button", { name: t("local.stop") }) as HTMLButtonElement).disabled).toBe(true);
        expect((screen.getByRole("button", { name: t("local.restart") }) as HTMLButtonElement).disabled).toBe(true);
        await act(async () => {
            resolveStop(localServerState({ status: "stopped", port: 7480, version: "0.3.0" }));
            await pending;
        });
        await waitFor(() => {
            expect(screen.getByRole("status").textContent).toBe(t("local.status.stopped"));
        });
        expect(screen.getByRole("button", { name: t("local.start") })).not.toBeNull();
    });

    it("restarts the server with the restarting state", async () => {
        let resolveRestart!: (state: LocalServerState) => void;
        const pending = new Promise<LocalServerState>((resolve) => {
            resolveRestart = resolve;
        });
        const { mocks } = renderPage();
        mocks.localRestart.mockReturnValueOnce(pending);
        fireEvent.click(screen.getByRole("button", { name: t("local.restart") }));
        expect(mocks.localRestart).toHaveBeenCalledTimes(1);
        const busy = (await screen.findByRole("button", { name: t("local.status.restarting") })) as HTMLButtonElement;
        expect(busy.disabled).toBe(true);
        expect(screen.getByRole("status").textContent).toBe(t("local.status.restarting"));
        await act(async () => {
            resolveRestart(runningState({ port: 7490, version: "0.3.1" }));
            await pending;
        });
        await waitFor(() => {
            expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        });
        expect(screen.getByText("http://127.0.0.1:7490")).not.toBeNull();
        expect(screen.getByText("v0.3.1")).not.toBeNull();
    });

    it("shows an action error when a server action rejects", async () => {
        const { mocks } = renderPage();
        mocks.localStop.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        fireEvent.click(screen.getByRole("button", { name: t("local.stop") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        expect((screen.getByRole("button", { name: t("local.stop") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("polls local-state and reflects external transitions", async () => {
        vi.useFakeTimers();
        const { mocks } = renderPage();
        expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        mocks.setLocalState(
            localServerState({ status: "failed", port: 7480, version: "0.3.0", lastError: "crash loop" }),
        );
        await act(async () => {
            await vi.advanceTimersByTimeAsync(1000);
        });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.failed"));
        expect(screen.getByRole("alert").textContent).toBe(t("local.failedBanner", { error: "crash loop" }));
    });

    it("ignores polling failures", async () => {
        vi.useFakeTimers();
        const { mocks } = renderPage();
        mocks.localState.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        await act(async () => {
            await vi.advanceTimersByTimeAsync(1000);
        });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        expect(screen.queryByRole("alert")).toBeNull();
    });
});

describe("LocalServerPage folders", () => {
    it("opens the data and logs folders", async () => {
        const { mocks } = renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.folders.data") }));
        await waitFor(() => {
            expect(mocks.localOpenFolder).toHaveBeenCalledWith("data");
        });
        fireEvent.click(screen.getByRole("button", { name: t("local.folders.logs") }));
        await waitFor(() => {
            expect(mocks.localOpenFolder).toHaveBeenCalledWith("logs");
        });
    });

    it("disables folder buttons while opening and shows failures", async () => {
        let resolveOpen!: (result: { ok: true }) => void;
        const pending = new Promise<{ ok: true }>((resolve) => {
            resolveOpen = resolve;
        });
        const { mocks } = renderPage();
        mocks.localOpenFolder.mockReturnValueOnce(pending);
        fireEvent.click(screen.getByRole("button", { name: t("local.folders.data") }));
        expect((screen.getByRole("button", { name: t("local.folders.logs") }) as HTMLButtonElement).disabled).toBe(true);
        await act(async () => {
            resolveOpen({ ok: true });
            await pending;
        });
        mocks.localOpenFolder.mockResolvedValueOnce({ ok: false, code: "open_failed" });
        fireEvent.click(screen.getByRole("button", { name: t("local.folders.logs") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
    });

    it("handles a rejected open folder call", async () => {
        const { mocks } = renderPage();
        mocks.localOpenFolder.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        fireEvent.click(screen.getByRole("button", { name: t("local.folders.data") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
    });
});

describe("LocalServerPage AI provider", () => {
    it("saves the provider and restarts the server", async () => {
        let resolveRestart!: (state: LocalServerState) => void;
        const pending = new Promise<LocalServerState>((resolve) => {
            resolveRestart = resolve;
        });
        const { mocks } = renderPage({ settings: settingsSnapshot({ setup: { hasLlmKey: false } }) });
        const key = screen.getByLabelText(t("ai.apiKeyLabel")) as HTMLInputElement;
        expect(key.placeholder).toBe("");
        fireEvent.change(screen.getByLabelText(t("ai.baseUrlLabel")), {
            target: { value: "https://llm.example.com/v1" },
        });
        fireEvent.change(screen.getByLabelText(t("ai.modelLabel")), { target: { value: "model-x" } });
        fireEvent.change(key, { target: { value: "sk-demo-key" } });
        mocks.localRestart.mockReturnValueOnce(pending);
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({
                setup: {
                    llmUrlBase: "https://llm.example.com/v1",
                    llmModel: "model-x",
                    llmApiKey: "sk-demo-key",
                },
            });
        });
        const busy = (await screen.findByRole("button", { name: t("local.status.restarting") })) as HTMLButtonElement;
        expect(busy.disabled).toBe(true);
        expect(screen.getByRole("status").textContent).toBe(t("local.status.restarting"));
        expect((screen.getByRole("button", { name: t("local.ai.saveRestart") }) as HTMLButtonElement).disabled).toBe(true);
        await act(async () => {
            resolveRestart(runningState());
            await pending;
        });
        await waitFor(() => {
            expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        });
        expect(mocks.localRestart).toHaveBeenCalledTimes(1);
        expect((screen.getByLabelText(t("ai.apiKeyLabel")) as HTMLInputElement).value).toBe("");
        expect((screen.getByLabelText(t("ai.apiKeyLabel")) as HTMLInputElement).placeholder).toBe(MASKED_TOKEN);
    });

    it("omits the API key when the field is blank", async () => {
        const { mocks } = renderPage();
        fireEvent.change(screen.getByLabelText(t("ai.modelLabel")), { target: { value: "model-y" } });
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({
                setup: {
                    llmUrlBase: "https://api.openai.com/v1",
                    llmModel: "model-y",
                },
            });
        });
        await waitFor(() => {
            expect(mocks.localRestart).toHaveBeenCalledTimes(1);
        });
    });

    it("validates the provider fields before saving", () => {
        const { mocks } = renderPage();
        fireEvent.change(screen.getByLabelText(t("ai.baseUrlLabel")), { target: { value: "" } });
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        expect(screen.getByRole("alert").textContent).toBe(t("local.ai.required"));
        expect(mocks.localSettingsSet).not.toHaveBeenCalled();

        fireEvent.change(screen.getByLabelText(t("ai.baseUrlLabel")), { target: { value: "ftp://example.com" } });
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        expect(screen.getByRole("alert").textContent).toBe(t("ai.invalidUrl"));
        expect(mocks.localSettingsSet).not.toHaveBeenCalled();
    });

    it("shows an error and skips the restart when saving fails", async () => {
        const { mocks } = renderPage();
        mocks.localSettingsSet.mockResolvedValueOnce({ ok: false, code: "write_failed" });
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(mocks.localRestart).not.toHaveBeenCalled();
        expect((screen.getByRole("button", { name: t("local.ai.saveRestart") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("shows an error when the restart after saving fails", async () => {
        const { mocks } = renderPage();
        mocks.localRestart.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(mocks.localRestart).toHaveBeenCalledTimes(1);
    });

    it("shows an error when saving rejects", async () => {
        const { mocks } = renderPage();
        mocks.localSettingsSet.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect((screen.getByLabelText(t("ai.apiKeyLabel")) as HTMLInputElement).disabled).toBe(false);
    });

    it("keeps the values when the settings request fails", async () => {
        const { mocks } = renderPage();
        mocks.localSettingsSet.mockResolvedValueOnce({
            ok: false,
            code: "secrets_unavailable",
        } satisfies LocalSettingsSetResult);
        fireEvent.change(screen.getByLabelText(t("ai.modelLabel")), { target: { value: "model-z" } });
        fireEvent.click(screen.getByRole("button", { name: t("local.ai.saveRestart") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect((screen.getByLabelText(t("ai.modelLabel")) as HTMLInputElement).value).toBe("model-z");
    });
});

describe("LocalServerPage preferences", () => {
    it("toggles start at login and keep running", async () => {
        const { mocks } = renderPage();
        const startLogin = screen.getByRole("switch", { name: t("local.prefs.startLogin") }) as HTMLButtonElement;
        fireEvent.click(startLogin);
        expect(startLogin.getAttribute("aria-checked")).toBe("false");
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({ startAtLogin: false });
        });
        await waitFor(() => {
            expect((screen.getByRole("switch", { name: t("local.prefs.startLogin") }) as HTMLButtonElement).disabled).toBe(
                false,
            );
        });
        const keepRunning = screen.getByRole("switch", { name: t("local.prefs.keepRunning") }) as HTMLButtonElement;
        fireEvent.click(keepRunning);
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({ keepRunning: false });
        });
    });

    it("reverts the toggle when saving returns an error", async () => {
        const { mocks } = renderPage();
        mocks.localSettingsSet.mockResolvedValueOnce({ ok: false, code: "write_failed" });
        const toggle = screen.getByRole("switch", { name: t("local.prefs.startLogin") }) as HTMLButtonElement;
        fireEvent.click(toggle);
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect((screen.getByRole("switch", { name: t("local.prefs.startLogin") }) as HTMLButtonElement).getAttribute(
            "aria-checked",
        )).toBe("true");
    });

    it("reverts the toggle when saving rejects", async () => {
        const { mocks } = renderPage();
        mocks.localSettingsSet.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        fireEvent.click(screen.getByRole("switch", { name: t("local.prefs.keepRunning") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(
            (screen.getByRole("switch", { name: t("local.prefs.keepRunning") }) as HTMLButtonElement).getAttribute(
                "aria-checked",
            ),
        ).toBe("true");
    });

    it("disables both toggles while a preference is saving", async () => {
        let resolveSave!: (value: LocalSettingsSetResult) => void;
        const pending = new Promise<LocalSettingsSetResult>((resolve) => {
            resolveSave = resolve;
        });
        const { mocks } = renderPage();
        mocks.localSettingsSet.mockReturnValueOnce(pending);
        fireEvent.click(screen.getByRole("switch", { name: t("local.prefs.startLogin") }));
        await waitFor(() => {
            expect((screen.getByRole("switch", { name: t("local.prefs.keepRunning") }) as HTMLButtonElement).disabled).toBe(
                true,
            );
        });
        expect(mocks.localSettingsSet).toHaveBeenCalledTimes(1);
        await act(async () => {
            resolveSave({ ok: true, settings: settingsSnapshot({ startAtLogin: false }) });
            await pending;
        });
        await waitFor(() => {
            expect((screen.getByRole("switch", { name: t("local.prefs.keepRunning") }) as HTMLButtonElement).disabled).toBe(
                false,
            );
        });
    });
});

describe("LocalServerPage access token", () => {
    it("reveals the token with the warning and hides it again", async () => {
        const { mocks } = renderPage();
        expect(tokenValue()).toBe(MASKED_TOKEN);
        expect(screen.queryByText(t("local.token.warning"))).toBeNull();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await waitFor(() => {
            expect(tokenValue()).toBe(TEST_TOKEN);
        });
        expect(mocks.localRevealToken).toHaveBeenCalledTimes(1);
        expect(screen.getByText(t("local.token.warning"))).not.toBeNull();
        const hide = screen.getByRole("button", { name: t("local.token.hide") });
        fireEvent.click(hide);
        expect(tokenValue()).toBe(MASKED_TOKEN);
        expect(screen.queryByText(t("local.token.warning"))).toBeNull();
        expect(document.body.textContent ?? "").not.toContain(TEST_TOKEN);
    });

    it("re-hides the token on window blur", async () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await waitFor(() => {
            expect(tokenValue()).toBe(TEST_TOKEN);
        });
        fireEvent(window, new Event("blur"));
        expect(tokenValue()).toBe(MASKED_TOKEN);
        expect(document.body.textContent ?? "").not.toContain(TEST_TOKEN);
    });

    it("re-hides the token on page hide", async () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await waitFor(() => {
            expect(tokenValue()).toBe(TEST_TOKEN);
        });
        fireEvent(window, new Event("pagehide"));
        expect(tokenValue()).toBe(MASKED_TOKEN);
        expect(document.body.textContent ?? "").not.toContain(TEST_TOKEN);
    });

    it("shows an error when the token is unavailable", async () => {
        renderPage({
            bridge: { token: { ok: false, code: "token_unavailable" } satisfies LocalTokenResult },
        });
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(tokenValue()).toBe(MASKED_TOKEN);
        expect(screen.queryByText(t("local.token.warning"))).toBeNull();
    });

    it("shows an error when revealing rejects", async () => {
        const { mocks } = renderPage();
        mocks.localRevealToken.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(tokenValue()).toBe(MASKED_TOKEN);
    });

    it("copies the token while keeping it hidden", async () => {
        const writeText = installClipboard();
        const { mocks } = renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.copy") }));
        await waitFor(() => {
            expect(writeText).toHaveBeenCalledWith(TEST_TOKEN);
        });
        expect(mocks.localRevealToken).toHaveBeenCalledTimes(1);
        expect(tokenValue()).toBe(MASKED_TOKEN);
        expect(screen.queryByText(t("local.token.warning"))).toBeNull();
        expect(document.body.textContent ?? "").not.toContain(TEST_TOKEN);
        await screen.findByRole("button", { name: t("local.token.copied") });
    });

    it("copies the revealed token and resets the copied label", async () => {
        vi.useFakeTimers();
        const writeText = installClipboard();
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await act(async () => {
            await Promise.resolve();
        });
        expect(tokenValue()).toBe(TEST_TOKEN);
        fireEvent.click(screen.getByRole("button", { name: t("local.token.copy") }));
        await act(async () => {
            await Promise.resolve();
        });
        expect(writeText).toHaveBeenCalledWith(TEST_TOKEN);
        expect(screen.getByRole("button", { name: t("local.token.copied") })).not.toBeNull();
        await act(async () => {
            await vi.advanceTimersByTimeAsync(2000);
        });
        expect(screen.getByRole("button", { name: t("local.token.copy") })).not.toBeNull();
    });

    it("shows an error when the clipboard write fails", async () => {
        const writeText = vi.fn(async () => {
            throw new Error("clipboard denied");
        });
        installClipboard(writeText);
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.copy") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(screen.getByRole("button", { name: t("local.token.copy") })).not.toBeNull();
    });

    it("shows an error when the clipboard is unavailable", async () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.copy") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(tokenValue()).toBe(MASKED_TOKEN);
    });

    it("never logs the token", async () => {
        const spies = [
            vi.spyOn(console, "log"),
            vi.spyOn(console, "info"),
            vi.spyOn(console, "warn"),
            vi.spyOn(console, "error"),
            vi.spyOn(console, "debug"),
        ];
        const writeText = installClipboard();
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await waitFor(() => {
            expect(tokenValue()).toBe(TEST_TOKEN);
        });
        fireEvent.click(screen.getByRole("button", { name: t("local.token.copy") }));
        await waitFor(() => {
            expect(writeText).toHaveBeenCalledWith(TEST_TOKEN);
        });
        for (const spy of spies) {
            for (const call of spy.mock.calls) {
                expect(JSON.stringify(call)).not.toContain(TEST_TOKEN);
            }
        }
    });

    it("shows an error when the bridge is missing", async () => {
        renderPage();
        delete window.desktop;
        fireEvent.click(screen.getByRole("button", { name: t("local.token.show") }));
        await waitFor(() => {
            expect(screen.getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(tokenValue()).toBe(MASKED_TOKEN);
    });
});

describe("LocalServerPage switch to remote", () => {
    it("opens the stop dialog with Stop focused and hides the page from assistive tech", () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        const dialog = screen.getByRole("dialog", { name: t("stopDialog.title") });
        expect(within(dialog).getByText(t("stopDialog.body"))).not.toBeNull();
        const confirm = within(dialog).getByRole("button", { name: t("stopDialog.confirm") });
        expect(document.activeElement).toBe(confirm);
        expect(screen.queryByRole("heading", { level: 1, name: t("local.title") })).toBeNull();
    });

    it("cancels with the Cancel button and restores focus", () => {
        const { mocks } = renderPage();
        const trigger = screen.getByRole("button", { name: t("local.switchRemote") });
        fireEvent.click(trigger);
        const dialog = screen.getByRole("dialog", { name: t("stopDialog.title") });
        fireEvent.click(within(dialog).getByRole("button", { name: t("stopDialog.cancel") }));
        expect(screen.queryByRole("dialog")).toBeNull();
        expect(mocks.choose).not.toHaveBeenCalled();
        expect(document.activeElement).toBe(trigger);
        expect(screen.getByRole("heading", { level: 1, name: t("local.title") })).not.toBeNull();
    });

    it("cancels on Escape", () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        expect(screen.getByRole("dialog")).not.toBeNull();
        fireEvent.keyDown(document, { key: "Escape" });
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("cancels when the backdrop is pressed", () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        const dialog = screen.getByRole("dialog");
        const backdrop = dialog.parentElement as HTMLElement;
        fireEvent.mouseDown(backdrop);
        expect(screen.queryByRole("dialog")).toBeNull();
    });

    it("keeps the dialog open when the backdrop press starts inside the dialog", () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        const dialog = screen.getByRole("dialog");
        fireEvent.mouseDown(dialog);
        expect(screen.getByRole("dialog")).not.toBeNull();
    });

    it("traps Tab focus between Cancel and Stop", () => {
        renderPage();
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        const dialog = screen.getByRole("dialog");
        const cancel = within(dialog).getByRole("button", { name: t("stopDialog.cancel") });
        const confirm = within(dialog).getByRole("button", { name: t("stopDialog.confirm") });
        expect(document.activeElement).toBe(confirm);
        fireEvent.keyDown(confirm, { key: "Tab" });
        expect(document.activeElement).toBe(cancel);
        fireEvent.keyDown(cancel, { key: "Tab", shiftKey: true });
        expect(document.activeElement).toBe(confirm);
    });

    it("confirms with choose remote and disables the buttons while switching", async () => {
        let resolveChoose!: () => void;
        const pending = new Promise<void>((resolve) => {
            resolveChoose = resolve;
        });
        const { mocks } = renderPage();
        mocks.choose.mockReturnValueOnce(pending);
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        const dialog = screen.getByRole("dialog");
        const confirm = within(dialog).getByRole("button", { name: t("stopDialog.confirm") }) as HTMLButtonElement;
        fireEvent.click(confirm);
        fireEvent.click(confirm);
        expect(mocks.choose).toHaveBeenCalledTimes(1);
        expect(mocks.choose).toHaveBeenCalledWith("remote");
        await waitFor(() => {
            expect(
                (within(dialog).getByRole("button", { name: t("stopDialog.confirm") }) as HTMLButtonElement).disabled,
            ).toBe(true);
        });
        expect(
            (within(dialog).getByRole("button", { name: t("stopDialog.cancel") }) as HTMLButtonElement).disabled,
        ).toBe(true);
        await act(async () => {
            resolveChoose();
            await pending;
        });
        await waitFor(() => {
            expect(screen.queryByRole("dialog")).toBeNull();
        });
    });

    it("keeps the dialog open and shows an error when switching rejects", async () => {
        const { mocks } = renderPage();
        mocks.choose.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        const dialog = screen.getByRole("dialog");
        fireEvent.click(within(dialog).getByRole("button", { name: t("stopDialog.confirm") }));
        await waitFor(() => {
            expect(within(screen.getByRole("dialog")).getByRole("alert").textContent).toBe(t("common.actionFailed"));
        });
        expect(screen.getByRole("dialog")).not.toBeNull();
        expect(
            (within(screen.getByRole("dialog")).getByRole("button", { name: t("stopDialog.confirm") }) as HTMLButtonElement)
                .disabled,
        ).toBe(false);
    });

    it("shows an error when the bridge is missing", () => {
        renderPage();
        delete window.desktop;
        fireEvent.click(screen.getByRole("button", { name: t("local.switchRemote") }));
        const dialog = screen.getByRole("dialog");
        fireEvent.click(within(dialog).getByRole("button", { name: t("stopDialog.confirm") }));
        expect(within(dialog).getByRole("alert").textContent).toBe(t("common.actionFailed"));
    });

    it("does not open the dialog while a server action is pending", async () => {
        let resolveStop!: (state: LocalServerState) => void;
        const pending = new Promise<LocalServerState>((resolve) => {
            resolveStop = resolve;
        });
        const { mocks } = renderPage();
        mocks.localStop.mockReturnValueOnce(pending);
        fireEvent.click(screen.getByRole("button", { name: t("local.stop") }));
        const switchButton = screen.getByRole("button", { name: t("local.switchRemote") }) as HTMLButtonElement;
        expect(switchButton.disabled).toBe(true);
        fireEvent.click(switchButton);
        expect(screen.queryByRole("dialog")).toBeNull();
        await act(async () => {
            resolveStop(localServerState({ status: "stopped", port: 7480, version: "0.3.0" }));
            await pending;
        });
    });
});
