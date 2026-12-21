import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { LocalStepOutcome, ProvisionStepId } from "../../../shared/bridge";
import { createTranslator } from "../../i18n";
import { InstallingStep, LOCAL_STATE_POLL_MS } from "./InstallingStep";
import { installBridge, localServerState, PRODUCT, stepOutcome } from "../test-support";

const t = createTranslator("en-US");

afterEach(() => {
    cleanup();
    delete window.desktop;
    vi.useRealTimers();
});

function renderStep(onComplete = vi.fn(), localState = localServerState(), onBackToWelcome = vi.fn()) {
    render(
        <InstallingStep
            t={t}
            productName={PRODUCT}
            localState={localState}
            onComplete={onComplete}
            onBackToWelcome={onBackToWelcome}
        />,
    );
    return { onComplete, onBackToWelcome };
}

function failure(step: ProvisionStepId, code: string, message: string): LocalStepOutcome {
    return stepOutcome(step, {
        ok: false,
        error: { code, message, step },
        state: localServerState({}),
    });
}

describe("InstallingStep", () => {
    it("runs every provisioning step in order and starts the server", async () => {
        const mocks = installBridge();
        const { onComplete } = renderStep();
        await waitFor(() => {
            expect(onComplete).toHaveBeenCalledTimes(1);
        });
        expect(mocks.localRunStep.mock.calls.map((call) => call[0])).toEqual([
            "check",
            "config",
            "token",
            "migrate",
            "model",
            "organization",
        ]);
        expect(mocks.localStart).toHaveBeenCalledTimes(1);
        expect(onComplete).toHaveBeenCalledWith(
            expect.objectContaining({ status: "running", port: 7480, version: "0.1.0" }),
        );
        expect(screen.getAllByText(t("install.stepDone"))).toHaveLength(6);
    });

    it("shows the installing layout, the step list and the progress bar while running", async () => {
        const mocks = installBridge();
        let resolveCheck!: (outcome: LocalStepOutcome) => void;
        mocks.localRunStep.mockImplementationOnce(
            () =>
                new Promise<LocalStepOutcome>((resolve) => {
                    resolveCheck = resolve;
                }),
        );
        renderStep();
        expect(screen.getByRole("heading", { level: 1, name: t("install.title") })).not.toBeNull();
        expect(screen.getByText(t("install.eyebrow"))).not.toBeNull();
        expect(screen.getByText(t("install.subtitle"))).not.toBeNull();
        expect(screen.getByText(t("install.step.dirs", { product: PRODUCT }))).not.toBeNull();
        expect(screen.getByText(t("install.step.config", { product: PRODUCT }))).not.toBeNull();
        expect(screen.getByText(t("install.step.db", { product: PRODUCT }))).not.toBeNull();
        expect(screen.getByText(t("install.step.model", { product: PRODUCT }))).not.toBeNull();
        expect(screen.getByText(t("install.step.start", { product: PRODUCT }))).not.toBeNull();
        expect(screen.getByText(t("install.step.org", { product: PRODUCT }))).not.toBeNull();
        const bar = screen.getByRole("progressbar", { name: t("install.progressLabel") });
        expect(bar.getAttribute("aria-valuenow")).toBe("8");
        expect(screen.getByRole("button", { name: t("setup.cancel") })).not.toBeNull();
        await act(async () => {
            resolveCheck(stepOutcome("check", { state: localServerState({ completedSteps: ["check"] }) }));
        });
    });

    it("polls the local server state while installing", async () => {
        vi.useFakeTimers();
        const mocks = installBridge();
        let resolveCheck!: (outcome: LocalStepOutcome) => void;
        mocks.localRunStep.mockImplementationOnce(
            () =>
                new Promise<LocalStepOutcome>((resolve) => {
                    resolveCheck = resolve;
                }),
        );
        renderStep();
        await act(async () => {
            await Promise.resolve();
        });
        expect(mocks.localState).not.toHaveBeenCalled();
        await act(async () => {
            await vi.advanceTimersByTimeAsync(LOCAL_STATE_POLL_MS);
        });
        expect(mocks.localState).toHaveBeenCalledTimes(1);
        await act(async () => {
            resolveCheck(stepOutcome("check", { state: localServerState({ completedSteps: ["check"] }) }));
        });
    });

    it("pauses on a failed step, shows the details and retries from that step", async () => {
        const mocks = installBridge();
        let failModel = true;
        mocks.localRunStep.mockImplementation(async (step) => {
            if (step === "model" && failModel) {
                failModel = false;
                return failure("model", "timeout", "GET models/search-v1.bin timed out after 30 s (network reset).");
            }
            const state = await mocks.localState();
            return stepOutcome(step, { state });
        });
        const { onComplete } = renderStep();
        await screen.findByRole("heading", {
            level: 1,
            name: t("install.errorTitle", { step: t("install.step.model", { product: PRODUCT }) }),
        });
        expect(screen.getByText(t("install.pausedEyebrow"))).not.toBeNull();
        expect(screen.getByText(t("install.pausedSubtitle"))).not.toBeNull();
        expect(screen.getByText(t("install.errorDetails"))).not.toBeNull();
        expect(screen.getByText("GET models/search-v1.bin timed out after 30 s (network reset).")).not.toBeNull();
        expect(screen.getByText(t("install.stepFailed"))).not.toBeNull();
        expect(screen.queryByRole("progressbar")).toBeNull();
        expect(onComplete).not.toHaveBeenCalled();
        fireEvent.click(screen.getByRole("button", { name: t("setup.retry") }));
        await waitFor(() => {
            expect(onComplete).toHaveBeenCalledTimes(1);
        });
        const calls = mocks.localRunStep.mock.calls.map((call) => call[0]);
        expect(calls.filter((step) => step === "check")).toHaveLength(1);
        expect(calls.filter((step) => step === "model")).toHaveLength(2);
        expect(calls.filter((step) => step === "organization")).toHaveLength(1);
    });

    it("cancels a running step, stops any server and shows the cancelled state", async () => {
        const mocks = installBridge();
        let resolveModel!: (outcome: LocalStepOutcome) => void;
        let modelCalls = 0;
        mocks.localRunStep.mockImplementation((step) => {
            if (step === "model" && modelCalls === 0) {
                modelCalls += 1;
                return new Promise<LocalStepOutcome>((resolve) => {
                    resolveModel = resolve;
                });
            }
            return Promise.resolve(stepOutcome(step, { state: localServerState({ completedSteps: [step] }) }));
        });
        const { onComplete, onBackToWelcome } = renderStep();
        await waitFor(() => {
            expect(mocks.localRunStep).toHaveBeenCalledTimes(5);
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
                    error: { code: "cancelled", message: "provisioning cancelled", step: "model" },
                    state: localServerState({}),
                }),
            );
        });
        await screen.findByRole("heading", { level: 1, name: t("install.cancelledTitle") });
        expect(mocks.localStop).toHaveBeenCalledTimes(1);
        expect(screen.getByText(t("install.cancelledBody"))).not.toBeNull();
        expect(screen.getByText(t("install.cancelledNotice", { product: PRODUCT }))).not.toBeNull();
        expect(onComplete).not.toHaveBeenCalled();
        fireEvent.click(screen.getByRole("button", { name: t("install.backWelcome") }));
        expect(onBackToWelcome).toHaveBeenCalledTimes(1);
    });

    it("starts over from the first unfinished step after a cancellation", async () => {
        const mocks = installBridge();
        let resolveModel!: (outcome: LocalStepOutcome) => void;
        let modelCalls = 0;
        mocks.localRunStep.mockImplementation((step) => {
            if (step === "model" && modelCalls === 0) {
                modelCalls += 1;
                return new Promise<LocalStepOutcome>((resolve) => {
                    resolveModel = resolve;
                });
            }
            return Promise.resolve(stepOutcome(step, { state: localServerState({ completedSteps: [step] }) }));
        });
        const { onComplete } = renderStep();
        await waitFor(() => {
            expect(mocks.localRunStep).toHaveBeenCalledTimes(5);
        });
        fireEvent.click(screen.getByRole("button", { name: t("setup.cancel") }));
        await act(async () => {
            resolveModel(stepOutcome("model", { ok: false, cancelled: true, error: { code: "cancelled", message: "cancelled", step: "model" }, state: localServerState({}) }));
        });
        await screen.findByRole("heading", { level: 1, name: t("install.cancelledTitle") });
        fireEvent.click(screen.getByRole("button", { name: t("install.startOver") }));
        await waitFor(() => {
            expect(onComplete).toHaveBeenCalledTimes(1);
        });
        const calls = mocks.localRunStep.mock.calls.map((call) => call[0]);
        expect(calls).toEqual(["check", "config", "token", "migrate", "model", "model", "organization"]);
    });

    it("fails at the server start with the last error and can be cancelled", async () => {
        const mocks = installBridge();
        mocks.localStart.mockResolvedValueOnce(
            localServerState({
                status: "failed",
                port: 7480,
                version: "0.1.0",
                lastError: "port 7480 is already in use",
                completedSteps: ["check", "config", "token", "migrate", "model"],
            }),
        );
        renderStep();
        await screen.findByRole("heading", {
            level: 1,
            name: t("install.errorTitle", { step: t("install.step.start", { product: PRODUCT }) }),
        });
        expect(screen.getByText("port 7480 is already in use")).not.toBeNull();
        fireEvent.click(screen.getByRole("button", { name: t("setup.cancel") }));
        await screen.findByRole("heading", { level: 1, name: t("install.cancelledTitle") });
        expect(mocks.localStop).toHaveBeenCalledTimes(1);
    });

    it("resumes from the first unfinished step using the persisted completed steps", async () => {
        const completed: ProvisionStepId[] = ["check", "config", "migrate", "token"];
        const localState = localServerState({ completedSteps: completed });
        const mocks = installBridge({ localState });
        const { onComplete } = renderStep(vi.fn(), localState);
        await waitFor(() => {
            expect(onComplete).toHaveBeenCalledTimes(1);
        });
        expect(mocks.localRunStep.mock.calls.map((call) => call[0])).toEqual(["model", "organization"]);
        expect(mocks.localStart).toHaveBeenCalledTimes(1);
    });

    it("marks a skipped model step and still completes", async () => {
        const mocks = installBridge();
        mocks.localRunStep.mockImplementation(async (step) => {
            if (step === "model") {
                return stepOutcome("model", { skipped: true, state: localServerState({ completedSteps: ["model"] }) });
            }
            return stepOutcome(step, { state: localServerState({ completedSteps: [step] }) });
        });
        const { onComplete } = renderStep();
        await waitFor(() => {
            expect(onComplete).toHaveBeenCalledTimes(1);
        });
        expect(screen.getByText(t("install.stepSkipped"))).not.toBeNull();
    });
});
