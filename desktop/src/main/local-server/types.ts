export type LocalServerStatus = "stopped" | "starting" | "running" | "restarting" | "failed";

export type LocalServerState = {
    status: LocalServerStatus;
    port: number | null;
    version: string | null;
    lastError: string | null;
    updatedAt: string | null;
    completedSteps: ProvisionStepId[];
};

export type LocalServerEnv = Readonly<Record<string, string>>;

export type ProvisionStepId = "check" | "config" | "migrate" | "model" | "token" | "organization";

export type LlmProviderInput = {
    urlBase: string;
    model: string;
    keyEnv?: string;
};

export const PROVISION_STEP_IDS: readonly ProvisionStepId[] = [
    "check",
    "config",
    "migrate",
    "model",
    "token",
    "organization",
];

export const DEFAULT_LLM_KEY_ENV = "POPH_DESKTOP_LLM_KEY";

export const DEFAULT_GLOBAL_TOKEN_LABEL = "desktop";

export function emptyLocalServerState(): LocalServerState {
    return {
        status: "stopped",
        port: null,
        version: null,
        lastError: null,
        updatedAt: null,
        completedSteps: [],
    };
}
