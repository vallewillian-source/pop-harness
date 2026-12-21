import { cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { createTranslator } from "../../i18n";
import { CheckStep } from "./CheckStep";
import { localServerState, stepOutcome } from "../test-support";

const t = createTranslator("en-US");
const pt = createTranslator("pt-BR");

afterEach(() => {
    cleanup();
});

function renderStep(overrides: Partial<Parameters<typeof CheckStep>[0]> = {}) {
    const props: Parameters<typeof CheckStep>[0] = {
        t,
        platform: "Linux x64",
        memory: 16,
        outcome: null,
        running: false,
        requestFailed: false,
        onRetry: vi.fn(),
        onBack: vi.fn(),
        onContinue: vi.fn(),
        ...overrides,
    };
    render(<CheckStep {...props} />);
    return props;
}

const okOutcome = stepOutcome("check", {
    output: "poph 0.1.0\nport = 7480",
    state: localServerState({ port: 7480, version: "0.1.0", completedSteps: ["check"] }),
});

describe("CheckStep", () => {
    it("shows the running state while the check runs", () => {
        renderStep({ running: true });
        expect(screen.getByRole("heading", { level: 1, name: t("check.title") })).not.toBeNull();
        expect(screen.getByText(t("check.running"))).not.toBeNull();
        expect(screen.getByText(t("check.eyebrow"))).not.toBeNull();
        expect((screen.getByRole("button", { name: t("setup.continue") }) as HTMLButtonElement).disabled).toBe(true);
        expect(screen.getByRole("button", { name: t("setup.back") })).not.toBeNull();
    });

    it("lists every check with its detail when the check passes", () => {
        const props = renderStep({ outcome: okOutcome });
        expect(screen.getByText(t("check.osOk", { platform: "Linux x64" }))).not.toBeNull();
        expect(screen.getByText(t("check.diskOk"))).not.toBeNull();
        expect(screen.getByText(t("check.memoryOk", { memory: 16 }))).not.toBeNull();
        expect(screen.getByText(t("check.port", { port: 7480 }))).not.toBeNull();
        expect(screen.getByText(t("check.portOk"))).not.toBeNull();
        expect(screen.getByText(t("check.dataDirOk"))).not.toBeNull();
        expect(screen.getByText(t("check.binaryOk", { version: "0.1.0" }))).not.toBeNull();
        expect(screen.queryByText(t("check.failBanner"))).toBeNull();
        const continueButton = screen.getByRole("button", { name: t("setup.continue") }) as HTMLButtonElement;
        expect(continueButton.disabled).toBe(false);
        fireEvent.click(continueButton);
        expect(props.onContinue).toHaveBeenCalledTimes(1);
        expect(screen.getByText(t("setup.stepCounter", { current: 1, total: 4 }))).not.toBeNull();
    });

    it("hides the memory row when the device does not report memory", () => {
        renderStep({ outcome: okOutcome, memory: null });
        expect(screen.queryByText(t("check.memory"))).toBeNull();
    });

    it("shows the failed check with its cause and offers Try again", () => {
        const failed = stepOutcome("check", {
            ok: false,
            error: {
                code: "insufficient_disk",
                message: "at least 1073741824 bytes of free disk space are required",
                step: "check",
            },
            state: localServerState({}),
        });
        const props = renderStep({ outcome: failed });
        expect(screen.getByRole("alert")).not.toBeNull();
        expect(screen.getByText(t("check.failBanner"))).not.toBeNull();
        expect(screen.getByText(t("check.diskFail", { required: "1" }))).not.toBeNull();
        expect(screen.getAllByText(t("check.notChecked")).length).toBeGreaterThan(0);
        expect(screen.queryByRole("button", { name: t("setup.continue") })).toBeNull();
        const retry = screen.getByRole("button", { name: t("setup.retry") });
        fireEvent.click(retry);
        expect(props.onRetry).toHaveBeenCalledTimes(1);
    });

    it("maps a busy port and an unwritable folder to their rows", () => {
        const portFailed = stepOutcome("check", {
            ok: false,
            error: { code: "no_free_port", message: "no free port around 7480", step: "check" },
            state: localServerState({}),
        });
        renderStep({ outcome: portFailed, memory: null });
        expect(screen.getByText(t("check.portLabel"))).not.toBeNull();
        expect(screen.getByText(t("check.portFail"))).not.toBeNull();
        cleanup();
        const folderFailed = stepOutcome("check", {
            ok: false,
            error: { code: "data_folder_unwritable", message: "the server folder is not writable", step: "check" },
            state: localServerState({}),
        });
        renderStep({ outcome: folderFailed, memory: null });
        expect(screen.getByText(t("check.dataDirFail"))).not.toBeNull();
    });

    it("shows the backend cause when a binary check fails", () => {
        const failed = stepOutcome("check", {
            ok: false,
            error: { code: "binary_unavailable", message: "poph binary is not executable: /opt/poph", step: "check" },
            state: localServerState({}),
        });
        renderStep({ outcome: failed });
        expect(screen.getByText("poph binary is not executable: /opt/poph")).not.toBeNull();
    });

    it("shows the request failure banner and wires Back and Escape", () => {
        const props = renderStep({ requestFailed: true });
        expect(screen.getByText(t("common.actionFailed"))).not.toBeNull();
        fireEvent.click(screen.getByRole("button", { name: t("setup.back") }));
        expect(props.onBack).toHaveBeenCalledTimes(1);
        fireEvent.keyDown(document, { key: "Escape" });
        expect(props.onBack).toHaveBeenCalledTimes(2);
    });

    it("renders Portuguese copy", () => {
        renderStep({ t: pt, outcome: okOutcome });
        expect(screen.getByRole("heading", { level: 1, name: pt("check.title") })).not.toBeNull();
        expect(screen.getByText(pt("check.eyebrow"))).not.toBeNull();
        expect(screen.getByRole("button", { name: pt("setup.continue") })).not.toBeNull();
    });
});
