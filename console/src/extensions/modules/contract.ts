export const MODULE_ABI = 1;

export type ModuleLocale = "pt-BR" | "en-US";
export type ModuleTheme = "light" | "dark";

export type ModuleCapabilityStatus = "enabled" | "disabled" | "denied" | "unavailable";
export type ModuleDiscoveryStatus =
    | "disabled"
    | "probing"
    | "ready"
    | "unavailable"
    | "denied";

export type ModuleCapabilities = {
    readonly status: ModuleCapabilityStatus;
    readonly abi: number | null;
    readonly orgId: string | null;
    readonly features: readonly string[];
    readonly code?: string | null;
};

export type ModuleManifest = {
    readonly abi: number;
    readonly entry: string;
    readonly build_id: string;
};

export type ModuleRequestMethod = "GET" | "POST" | "PUT" | "PATCH" | "DELETE";

export type ModuleRequest = {
    readonly method: ModuleRequestMethod;
    readonly path: string;
    readonly body?: unknown;
    readonly headers?: Readonly<Record<string, string>>;
    readonly ifMatch?: string;
    readonly idempotencyKey?: string;
    readonly signal?: AbortSignal;
    readonly timeoutMs?: number;
};

export type ModuleResponse = {
    readonly status: number;
    readonly body: unknown;
    readonly etag?: string;
};

export type ModuleRequestFn = (request: ModuleRequest) => Promise<ModuleResponse>;

export type ModuleAssistantAskResult =
    | { readonly status: "ok"; readonly text: string }
    | { readonly status: "unavailable"; readonly reason: string };

export type ModuleAssistantAskOptions = {
    readonly signal?: AbortSignal;
    readonly timeoutMs?: number;
};

export type ModuleAssistantAskFn = (prompt: string, signal?: AbortSignal) => Promise<string>;

export type ModuleAssistant = {
    ask(
        prompt: string,
        options?: ModuleAssistantAskOptions,
    ): Promise<ModuleAssistantAskResult>;
};

export type ModuleHost = {
    readonly orgId: string;
    readonly locale: ModuleLocale;
    readonly theme: ModuleTheme;
    readonly path: string;
    readonly search: string;
    navigate(to: string): void;
    readonly request: ModuleRequestFn;
    openCase(caseId: string): Promise<void>;
    readonly assistant?: ModuleAssistant;
};

export type ModuleHandle = {
    update(nextHost: ModuleHost): void;
    unmount(): void;
};

export type LoadedModule = {
    mount(element: HTMLElement, host: ModuleHost): ModuleHandle;
};

export type ModuleLoader = (entry: string, assetsPrefix: string) => Promise<LoadedModule>;

export class ModuleError extends Error {
    readonly code: string;
    readonly status?: number;

    constructor(code: string, status?: number) {
        super(code);
        this.name = "ModuleError";
        this.code = code;
        this.status = status;
    }
}
