import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ServerState } from "../../shared/bridge";
import { createTranslator } from "../i18n";
import { LocalServerApp } from "./LocalServerApp";
import { installBridge, localServerState, runningState, serverState, settingsSnapshot } from "./test-support";

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
    delete window.desktop;
    document.title = "";
    document.documentElement.lang = "en";
});

describe("LocalServerApp", () => {
    it("loads the local page with the bridge state and settings", async () => {
        const mocks = installBridge({
            state: serverState(),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        render(<LocalServerApp />);
        await screen.findByRole("heading", { level: 1, name: t("local.title") });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.running"));
        expect(mocks.localState).toHaveBeenCalled();
        expect(mocks.localSettingsGet).toHaveBeenCalled();
        await waitFor(() => {
            expect(document.title).toBe(t("local.documentTitle", { product: "POP Harness" }));
            expect(document.documentElement.lang).toBe("en-US");
        });
        fireEvent.click(screen.getByRole("button", { name: t("local.stop") }));
        await waitFor(() => {
            expect(mocks.localStop).toHaveBeenCalledTimes(1);
        });
    });

    it("uses the bridge locale and Portuguese copy", async () => {
        installBridge({
            state: serverState({ locale: "pt-BR" }),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        render(<LocalServerApp />);
        await screen.findByRole("heading", { level: 1, name: pt("local.title") });
        await waitFor(() => {
            expect(document.title).toBe(pt("local.documentTitle", { product: "POP Harness" }));
            expect(document.documentElement.lang).toBe("pt-BR");
        });
        expect(screen.getByRole("status").textContent).toBe(pt("local.status.running"));
    });

    it("shows the loading state while the server state is pending", async () => {
        let resolveServer!: (state: ServerState) => void;
        const pending = new Promise<ServerState>((resolve) => {
            resolveServer = resolve;
        });
        const mocks = installBridge({
            state: serverState(),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        mocks.getServer.mockReturnValueOnce(pending);
        render(<LocalServerApp />);
        expect(screen.getByText(t("common.loading"))).not.toBeNull();
        await act(async () => {
            resolveServer(serverState());
            await pending;
        });
        await screen.findByRole("heading", { level: 1, name: t("local.title") });
    });

    it("degrades to the load error when the bridge is absent", async () => {
        render(<LocalServerApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("degrades when the bridge has no server state method", async () => {
        window.desktop = {} as never;
        render(<LocalServerApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("degrades when getServer rejects", async () => {
        const mocks = installBridge({
            state: serverState(),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        mocks.getServer.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        render(<LocalServerApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("degrades when the local-state method is missing", async () => {
        installBridge({
            state: serverState(),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        (window.desktop as unknown as Record<string, unknown>)["localState"] = undefined;
        render(<LocalServerApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("degrades when local-state rejects from an untrusted sender", async () => {
        const mocks = installBridge({
            state: serverState(),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        mocks.localState.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        render(<LocalServerApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("degrades when local-settings-get rejects", async () => {
        const mocks = installBridge({
            state: serverState(),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        mocks.localSettingsGet.mockRejectedValueOnce(new Error("Untrusted IPC sender"));
        render(<LocalServerApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("degrades when local-settings-get is missing", async () => {
        installBridge({
            state: serverState(),
            localState: runningState(),
            settings: settingsSnapshot(),
        });
        (window.desktop as unknown as Record<string, unknown>)["localSettingsGet"] = undefined;
        render(<LocalServerApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("renders a stopped local server from the bridge", async () => {
        installBridge({
            state: serverState(),
            localState: localServerState({ status: "stopped", port: 7480, version: "0.3.0" }),
            settings: settingsSnapshot(),
        });
        render(<LocalServerApp />);
        await screen.findByRole("heading", { level: 1, name: t("local.title") });
        expect(screen.getByRole("status").textContent).toBe(t("local.status.stopped"));
        expect(screen.getByRole("button", { name: t("local.start") })).not.toBeNull();
    });
});
