import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it } from "vitest";
import type { LocalStepOutcome, ServerState } from "../../shared/bridge";
import { createTranslator } from "../i18n";
import { SetupApp } from "./SetupApp";
import {
    installBridge,
    localServerState,
    PRODUCT,
    serverState,
    settingsSnapshot,
    stepOutcome,
} from "./test-support";

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
    delete window.desktop;
    document.title = "";
    document.documentElement.lang = "en";
});

function localChoiceState(overrides: Partial<ServerState> = {}): ServerState {
    return serverState({
        local: { enabled: true, serverKind: "local", origin: "http://127.0.0.1:7480" },
        ...overrides,
    });
}

describe("SetupApp", () => {
    it("shows loading while the server state is pending and the error when the bridge is missing", async () => {
        let resolveState!: (state: ServerState) => void;
        const pending = new Promise<ServerState>((resolve) => {
            resolveState = resolve;
        });
        const mocks = installBridge();
        mocks.getServer.mockReturnValueOnce(pending);
        render(<SetupApp />);
        expect(screen.getByText(t("common.loading"))).not.toBeNull();
        await act(async () => {
            resolveState(serverState());
            await pending;
        });
        await screen.findByRole("heading", { level: 1, name: t("welcome.title", { product: PRODUCT }) });
        cleanup();
        delete window.desktop;
        render(<SetupApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("shows the error when the local state cannot be loaded", async () => {
        const mocks = installBridge();
        mocks.localState.mockRejectedValueOnce(new Error("ipc failed"));
        render(<SetupApp />);
        await screen.findByText(t("common.loadError"));
    });

    it("opens the choice on a clean profile and chooses remote", async () => {
        const mocks = installBridge();
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("welcome.title", { product: PRODUCT }) });
        fireEvent.click(screen.getByRole("radio", { name: (name) => name.includes(t("welcome.remote.title")) }));
        fireEvent.click(screen.getByRole("button", { name: t("setup.continue") }));
        await waitFor(() => {
            expect(mocks.choose).toHaveBeenCalledWith("remote");
        });
        await waitFor(() => {
            expect(document.title).toBe(t("setup.documentTitle", { product: PRODUCT }));
        });
    });

    it("shows the Back action on the choice page when opened from the menu", async () => {
        const mocks = installBridge({
            state: serverState({ canCancel: true, local: { enabled: true, serverKind: "remote", origin: null } }),
        });
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("welcome.title", { product: PRODUCT }) });
        expect(
            screen.getByRole("radio", { name: (name) => name.includes(t("welcome.remote.title")) }).getAttribute(
                "aria-checked",
            ),
        ).toBe("true");
        fireEvent.click(screen.getByRole("button", { name: t("setup.back") }));
        await waitFor(() => {
            expect(mocks.cancel).toHaveBeenCalledWith("back");
        });
    });

    it("runs the local wizard from the automatic check to the running server", async () => {
        const mocks = installBridge({
            state: localChoiceState(),
            settings: settingsSnapshot(),
        });
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("check.title") });
        await waitFor(() => {
            expect(mocks.localCheck).toHaveBeenCalledTimes(1);
        });
        const continueButton = await waitFor(() => {
            const button = screen.getByRole("button", { name: t("setup.continue") }) as HTMLButtonElement;
            expect(button.disabled).toBe(false);
            return button;
        });
        expect(screen.getByText(t("check.port", { port: 7480 }))).not.toBeNull();
        expect(document.activeElement?.id).toBe("setup-check-title");
        fireEvent.click(continueButton);

        await screen.findByRole("heading", { level: 1, name: t("org.title") });
        const nameInput = screen.getByLabelText(t("org.nameLabel")) as HTMLInputElement;
        expect(nameInput.value).toBe("My organization");
        fireEvent.change(nameInput, { target: { value: "Acme" } });
        fireEvent.click(screen.getByRole("button", { name: t("setup.continue") }));
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({
                setup: { organizationName: "Acme", defaultLocale: "en-US" },
            });
        });

        await screen.findByRole("heading", { level: 1, name: t("ai.title") });
        fireEvent.change(screen.getByLabelText(t("ai.baseUrlLabel")), {
            target: { value: "https://llm.example.test/v1" },
        });
        fireEvent.change(screen.getByLabelText(t("ai.modelLabel")), { target: { value: "model-a" } });
        fireEvent.change(screen.getByLabelText(t("ai.apiKeyLabel")), { target: { value: "sk-test-secret" } });
        fireEvent.click(screen.getByRole("button", { name: t("ai.test") }));
        await screen.findByText(t("ai.testSuccess", { model: "model-a", ms: 312 }));
        expect(mocks.localTestLlm).toHaveBeenCalledWith({
            urlBase: "https://llm.example.test/v1",
            model: "model-a",
            apiKey: "sk-test-secret",
        });
        fireEvent.click(screen.getByRole("button", { name: t("setup.continue") }));
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({
                setup: {
                    llmUrlBase: "https://llm.example.test/v1",
                    llmModel: "model-a",
                    llmApiKey: "sk-test-secret",
                },
            });
        });

        await screen.findByRole("heading", { level: 1, name: t("knowledge.title") });
        fireEvent.click(screen.getByRole("button", { name: t("knowledge.startInstall") }));
        await waitFor(() => {
            expect(mocks.localSettingsSet).toHaveBeenCalledWith({ setup: { installModel: true } });
        });

        await screen.findByRole("heading", { level: 1, name: t("done.title") });
        expect(screen.getByText("http://127.0.0.1:7480")).not.toBeNull();
        expect(mocks.localRunStep.mock.calls.map((call) => call[0])).toEqual([
            "check",
            "config",
            "token",
            "migrate",
            "model",
            "organization",
        ]);
        expect(mocks.localStart).toHaveBeenCalledTimes(1);
        expect(screen.getByRole("checkbox")).not.toBeNull();
        fireEvent.click(screen.getByRole("button", { name: t("done.openConsole") }));
        await waitFor(() => {
            expect(mocks.choose).toHaveBeenCalledWith("local");
        });
    });

    it("moves on with Configure later without saving provider settings", async () => {
        const mocks = installBridge({
            state: localChoiceState(),
            localState: localServerState({ completedSteps: ["check"] }),
            settings: settingsSnapshot({ setup: { organizationName: "Acme" } }),
        });
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("ai.title") });
        fireEvent.click(screen.getByRole("button", { name: t("ai.configureLater") }));
        await screen.findByRole("heading", { level: 1, name: t("knowledge.title") });
        expect(mocks.localSettingsSet).not.toHaveBeenCalled();
    });

    it("resumes the installation from the first unfinished step", async () => {
        const localState = localServerState({ completedSteps: ["check", "config", "token", "migrate"] });
        const mocks = installBridge({
            state: localChoiceState(),
            localState,
        });
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("install.title") });
        await screen.findByRole("heading", { level: 1, name: t("done.title") });
        expect(mocks.localRunStep.mock.calls.map((call) => call[0])).toEqual(["model", "organization"]);
        expect(mocks.localCheck).not.toHaveBeenCalled();
    });

    it("resumes at the organization step when only the check is done", async () => {
        const mocks = installBridge({
            state: localChoiceState(),
            localState: localServerState({ completedSteps: ["check"] }),
        });
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("org.title") });
        expect(mocks.localCheck).not.toHaveBeenCalled();
    });

    it("returns to the choice from the check step", async () => {
        const mocks = installBridge({ state: localChoiceState() });
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("check.title") });
        await waitFor(() => {
            expect(mocks.localCheck).toHaveBeenCalledTimes(1);
        });
        fireEvent.click(screen.getByRole("button", { name: t("setup.back") }));
        await screen.findByRole("heading", { level: 1, name: t("welcome.title", { product: PRODUCT }) });
    });

    it("returns to the choice from the cancelled installation", async () => {
        const mocks = installBridge({
            state: localChoiceState(),
            localState: localServerState({ completedSteps: ["check", "config", "token", "migrate"] }),
        });
        let resolveModel!: (outcome: LocalStepOutcome) => void;
        mocks.localRunStep.mockImplementationOnce(
            () =>
                new Promise<LocalStepOutcome>((resolve) => {
                    resolveModel = resolve;
                }),
        );
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: t("install.title") });
        await waitFor(() => {
            expect(mocks.localRunStep).toHaveBeenCalledTimes(1);
        });
        fireEvent.click(screen.getByRole("button", { name: t("setup.cancel") }));
        await waitFor(() => {
            expect(mocks.localCancel).toHaveBeenCalledTimes(1);
        });
        await act(async () => {
            resolveModel(
                stepOutcome("model", {
                    ok: false,
                    cancelled: true,
                    error: { code: "cancelled", message: "cancelled", step: "model" },
                    state: localServerState({}),
                }),
            );
        });
        await screen.findByRole("heading", { level: 1, name: t("install.cancelledTitle") });
        fireEvent.click(screen.getByRole("button", { name: t("install.backWelcome") }));
        await screen.findByRole("heading", { level: 1, name: t("welcome.title", { product: PRODUCT }) });
    });

    it("uses the Portuguese locale and language", async () => {
        installBridge({ state: localChoiceState({ locale: "pt-BR" }) });
        render(<SetupApp />);
        await screen.findByRole("heading", { level: 1, name: pt("check.title") });
        expect(document.documentElement.lang).toBe("pt-BR");
        expect(document.title).toBe(pt("setup.documentTitle", { product: PRODUCT }));
        expect(screen.getByText(pt("check.eyebrow"))).not.toBeNull();
    });
});
