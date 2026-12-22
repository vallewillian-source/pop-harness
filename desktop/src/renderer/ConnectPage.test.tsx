import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { CancelAction, DesktopBridge, Locale, ProbeErrorCode, ProbeResult, RetryResult, SaveServerErrorCode, SaveServerResult, ServerState } from "../shared/bridge";
import type { ProductProfile } from "../shared/product";
import { ConnectPage } from "./ConnectPage";
import { createTranslator, type TranslationKey } from "./i18n";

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
        server: null,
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
    const saveServer = vi.fn(async (origin: string): Promise<SaveServerResult> => ({ ok: true, origin }));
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
        choose: vi.fn(async () => undefined),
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
    return { getServer, testServer, saveServer, cancel, retry, locale, bridge };
}

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
    delete window.desktop;
    document.title = "";
    document.documentElement.lang = "en";
});

function addressInput(): HTMLInputElement {
    return screen.getByLabelText(t("connect.addressLabel")) as HTMLInputElement;
}

function formOf(input: HTMLInputElement): HTMLFormElement {
    const form = input.closest("form");
    if (form === null) {
        throw new Error("form not found");
    }
    return form;
}

describe("ConnectPage", () => {
    it("shows loading while the state is pending", async () => {
        let resolveState!: (state: ServerState) => void;
        const pending = new Promise<ServerState>((resolve) => {
            resolveState = resolve;
        });
        const mocks = installBridge(serverState());
        mocks.getServer.mockReturnValueOnce(pending);
        render(<ConnectPage />);
        expect(screen.getByText(t("common.loading"))).not.toBeNull();
        expect(screen.queryByText(t("common.loadError"))).toBeNull();
        await act(async () => {
            resolveState(serverState());
            await pending;
        });
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
    });

    it("shows the profile product name when there is no logo", async () => {
        installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { level: 1, name: t("connect.title", { product: PRODUCT }) });
        expect(screen.getByText(PRODUCT)).not.toBeNull();
        expect(screen.queryByRole("img")).toBeNull();
    });

    it("renders the profile logo when provided", async () => {
        const logo = "data:image/svg+xml;base64,PHN2Zy8+";
        installBridge(serverState({ logoDataUrl: logo }));
        render(<ConnectPage />);
        const image = (await screen.findByRole("img", { name: PRODUCT })) as HTMLImageElement;
        expect(image.getAttribute("src")).toBe(logo);
        expect(screen.queryByText(PRODUCT)).toBeNull();
    });

    it("prefills the saved server and previews the normalized origin", async () => {
        installBridge(serverState({ server: "http://127.0.0.1:18491" }));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        expect(addressInput().value).toBe("http://127.0.0.1:18491");
        expect(screen.getByText("http://127.0.0.1:18491")).not.toBeNull();
        expect(screen.getByText(t("connect.normalizedLabel"))).not.toBeNull();
    });

    it("normalizes bare hosts and ports in the preview without saving", async () => {
        const mocks = installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value: "EXAMPLE.com:8443" } });
        await screen.findByText("https://example.com:8443");
        expect(screen.getByText(t("connect.normalizedLabel"))).not.toBeNull();
        expect(screen.queryByText(t("connect.insecureHttpWarning"))).toBeNull();
        fireEvent.change(input, { target: { value: "localhost:8080" } });
        await screen.findByText("http://localhost:8080");
        expect(screen.queryByText(t("connect.insecureHttpWarning"))).toBeNull();
        expect(mocks.testServer).not.toHaveBeenCalled();
        expect(mocks.saveServer).not.toHaveBeenCalled();
    });

    it("shows the insecure http warning for non-loopback http addresses", async () => {
        installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        fireEvent.change(addressInput(), { target: { value: "192.168.0.10:8080" } });
        await screen.findByText("http://192.168.0.10:8080");
        expect(screen.getByText(t("connect.insecureHttpWarning"))).not.toBeNull();
    });

    const invalidCases: Array<{ input: string; key: TranslationKey }> = [
        { input: "ftp://example.com", key: "connect.error.invalid_scheme" },
        { input: "http://example.com/path", key: "connect.error.path_not_allowed" },
        { input: "http://user:pass@example.com", key: "connect.error.credentials_not_allowed" },
        { input: "localhost:99999", key: "connect.error.invalid_port" },
        { input: "http://example..com", key: "connect.error.invalid_host" },
        { input: "example.com?q=1", key: "connect.error.query_not_allowed" },
        { input: "example.com#frag", key: "connect.error.fragment_not_allowed" },
        { input: "local host", key: "connect.error.invalid_input" },
        { input: "http://", key: "connect.error.invalid_host" },
    ];

    it.each(invalidCases)("refuses invalid input $input with an inline message and no probe", async ({ input: value, key }) => {
        const mocks = installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value } });
        await screen.findByText(t(key));
        expect(input.getAttribute("aria-invalid")).toBe("true");
        expect(screen.queryByText(t("connect.normalizedLabel"))).toBeNull();
        fireEvent.submit(formOf(input));
        expect(mocks.testServer).not.toHaveBeenCalled();
        expect(mocks.saveServer).not.toHaveBeenCalled();
    });

    it("shows the empty error only after submitting an empty address", async () => {
        const mocks = installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        expect(screen.queryByText(t("connect.error.empty"))).toBeNull();
        fireEvent.submit(formOf(input));
        expect(screen.getByText(t("connect.error.empty"))).not.toBeNull();
        expect(input.getAttribute("aria-invalid")).toBe("true");
        expect(mocks.testServer).not.toHaveBeenCalled();
    });

    it("clears the validation error when the address becomes valid", async () => {
        installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value: "ftp://example.com" } });
        await screen.findByText(t("connect.error.invalid_scheme"));
        fireEvent.change(input, { target: { value: "localhost:8080" } });
        await screen.findByText("http://localhost:8080");
        expect(screen.queryByText(t("connect.error.invalid_scheme"))).toBeNull();
        expect(input.getAttribute("aria-invalid")).toBeNull();
    });

    const probeErrors: ProbeErrorCode[] = [
        "invalid_address",
        "unreachable",
        "timeout",
        "tls_error",
        "not_harness",
        "invalid_response",
    ];

    it.each(probeErrors)("renders the typed probe error %s", async (code) => {
        const mocks = installBridge(serverState());
        mocks.testServer.mockResolvedValueOnce({ ok: false, code });
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value: "localhost:8080" } });
        await screen.findByText("http://localhost:8080");
        fireEvent.submit(formOf(input));
        const key = `probe.error.${code}` as TranslationKey;
        await screen.findByText(t(key, { product: PRODUCT }));
        expect(mocks.saveServer).not.toHaveBeenCalled();
        await waitFor(() => {
            expect((screen.getByRole("button", { name: t("connect.submit") }) as HTMLButtonElement).disabled).toBe(false);
        });
    });

    const saveErrors: SaveServerErrorCode[] = ["invalid_address", "not_prompt_mode", "write_failed"];

    it.each(saveErrors)("renders the typed save error %s", async (code) => {
        const mocks = installBridge(serverState());
        mocks.saveServer.mockResolvedValueOnce({ ok: false, code });
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value: "localhost:8080" } });
        await screen.findByText("http://localhost:8080");
        fireEvent.submit(formOf(input));
        const key = `save.error.${code}` as TranslationKey;
        await screen.findByText(t(key, { product: PRODUCT }));
        expect(mocks.saveServer).toHaveBeenCalledWith("http://localhost:8080");
    });

    it("probes the input and saves the normalized origin on success", async () => {
        const mocks = installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value: "localhost:8080/" } });
        await screen.findByText("http://localhost:8080");
        fireEvent.submit(formOf(input));
        await waitFor(() => {
            expect(mocks.saveServer).toHaveBeenCalledWith("http://localhost:8080");
        });
        expect(mocks.testServer).toHaveBeenCalledWith("localhost:8080/");
        expect(mocks.saveServer).toHaveBeenCalledTimes(1);
        expect(screen.queryByText(t("common.actionFailed"))).toBeNull();
    });

    it("disables the submit button and input while probing", async () => {
        const mocks = installBridge(serverState());
        let resolveProbe!: (result: ProbeResult) => void;
        const pendingProbe = new Promise<ProbeResult>((resolve) => {
            resolveProbe = resolve;
        });
        mocks.testServer.mockReturnValueOnce(pendingProbe);
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value: "localhost:8080" } });
        await screen.findByText("http://localhost:8080");
        fireEvent.submit(formOf(input));
        const busyButton = (await screen.findByRole("button", { name: t("connect.connecting") })) as HTMLButtonElement;
        expect(busyButton.disabled).toBe(true);
        expect(input.disabled).toBe(true);
        fireEvent.submit(formOf(input));
        expect(mocks.testServer).toHaveBeenCalledTimes(1);
        await act(async () => {
            resolveProbe({ ok: true, productName: PRODUCT, loginUrl: "" });
            await pendingProbe;
        });
        await waitFor(() => {
            expect(mocks.saveServer).toHaveBeenCalledTimes(1);
            expect((screen.getByRole("button", { name: t("connect.submit") }) as HTMLButtonElement).disabled).toBe(false);
        });
    });

    it("hides cancel when canCancel is false and ignores Escape", async () => {
        const mocks = installBridge(serverState({ canCancel: false }));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        expect(screen.queryByRole("button", { name: t("connect.cancel") })).toBeNull();
        fireEvent.keyDown(document, { key: "Escape" });
        expect(mocks.cancel).not.toHaveBeenCalled();
    });

    it("cancels with back when the cancel button is clicked", async () => {
        const mocks = installBridge(serverState({ canCancel: true, server: "http://127.0.0.1:18491" }));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const cancelButton = screen.getByRole("button", { name: t("connect.cancel") });
        fireEvent.click(cancelButton);
        await waitFor(() => {
            expect(mocks.cancel).toHaveBeenCalledWith("back");
        });
        expect(mocks.testServer).not.toHaveBeenCalled();
    });

    it("cancels with back when Escape is pressed", async () => {
        const mocks = installBridge(serverState({ canCancel: true }));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        fireEvent.keyDown(document, { key: "Escape" });
        await waitFor(() => {
            expect(mocks.cancel).toHaveBeenCalledWith("back");
        });
    });

    it("shows an error when cancel rejects", async () => {
        const mocks = installBridge(serverState({ canCancel: true }));
        mocks.cancel.mockRejectedValueOnce(new Error("failed"));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        fireEvent.click(screen.getByRole("button", { name: t("connect.cancel") }));
        await screen.findByText(t("common.actionFailed"));
        await waitFor(() => {
            expect((screen.getByRole("button", { name: t("connect.cancel") }) as HTMLButtonElement).disabled).toBe(false);
        });
    });

    it("shows an error when the probe rejects", async () => {
        const mocks = installBridge(serverState());
        mocks.testServer.mockRejectedValueOnce(new Error("ipc failed"));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const input = addressInput();
        fireEvent.change(input, { target: { value: "localhost:8080" } });
        await screen.findByText("http://localhost:8080");
        fireEvent.submit(formOf(input));
        await screen.findByText(t("common.actionFailed"));
        expect(mocks.saveServer).not.toHaveBeenCalled();
    });

    it("shows the unavailable state when the bridge is missing", async () => {
        render(<ConnectPage />);
        await screen.findByText(t("common.loadError"));
    });

    it("shows the unavailable state when the state read rejects", async () => {
        let rejectState!: (error: Error) => void;
        const pending = new Promise<ServerState>((_resolve, reject) => {
            rejectState = reject;
        });
        const mocks = installBridge(serverState());
        mocks.getServer.mockReturnValueOnce(pending);
        render(<ConnectPage />);
        expect(screen.getByText(t("common.loading"))).not.toBeNull();
        expect(screen.queryByText(t("common.loadError"))).toBeNull();
        await act(async () => {
            rejectState(new Error("settings unavailable"));
            await pending.catch(() => undefined);
        });
        await screen.findByText(t("common.loadError"));
    });

    it("shows the Back to choice link only for local profiles and calls backToChoice", async () => {
        const mocks = installBridge(serverState({ local: { enabled: true, serverKind: null, origin: null } }));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        const link = screen.getByRole("button", { name: t("connect.backToChoice") });
        fireEvent.click(link);
        await waitFor(() => {
            expect(mocks.bridge.backToChoice).toHaveBeenCalledTimes(1);
        });
    });

    it("hides the Back to choice link when local mode is disabled or the host lacks the channel", async () => {
        installBridge(serverState());
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        expect(screen.queryByRole("button", { name: t("connect.backToChoice") })).toBeNull();
        cleanup();

        const mocks = installBridge(serverState({ local: { enabled: true, serverKind: null, origin: null } }));
        const original = window.desktop;
        if (original !== undefined) {
            const withoutBack: Record<string, unknown> = { ...original };
            delete withoutBack["backToChoice"];
            window.desktop = withoutBack as unknown as DesktopBridge;
        }
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        expect(screen.queryByRole("button", { name: t("connect.backToChoice") })).toBeNull();
        expect(mocks.bridge.backToChoice).not.toHaveBeenCalled();
    });

    it("shows an error when backToChoice rejects", async () => {
        const mocks = installBridge(serverState({ local: { enabled: true, serverKind: null, origin: null } }));
        (mocks.bridge.backToChoice as unknown as { mockRejectedValueOnce: (error: Error) => void }).mockRejectedValueOnce(
            new Error("failed"),
        );
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        fireEvent.click(screen.getByRole("button", { name: t("connect.backToChoice") }));
        await screen.findByText(t("common.actionFailed"));
        expect((screen.getByRole("button", { name: t("connect.backToChoice") }) as HTMLButtonElement).disabled).toBe(false);
    });

    it("uses the locale from the bridge and falls back to en-US", async () => {
        const mocks = installBridge(serverState({ locale: "pt-BR" }));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: pt("connect.title", { product: PRODUCT }) });
        await waitFor(() => {
            expect(document.documentElement.lang).toBe("pt-BR");
            expect(document.title).toBe(pt("connect.documentTitle", { product: PRODUCT }));
        });
        cleanup();
        installBridge(serverState({ locale: "fr-FR" as Locale }));
        render(<ConnectPage />);
        await screen.findByRole("heading", { name: t("connect.title", { product: PRODUCT }) });
        await waitFor(() => {
            expect(document.documentElement.lang).toBe("en-US");
        });
        expect(mocks.getServer).toHaveBeenCalledTimes(1);
    });
});
