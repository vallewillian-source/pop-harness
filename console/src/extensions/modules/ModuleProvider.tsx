import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import { getToken } from "../../api/client";
import { useSession } from "../../session/Session";
import { loginMode } from "../../session/loginMode";
import type { UiModuleConfig } from "../../ui/config";
import { useUiConfig, useUiConfigReady } from "../../ui/UiConfigProvider";
import { loadModuleCapabilities } from "./capabilities";
import {
    ModuleError,
    type ModuleAssistantAskFn,
    type ModuleCapabilities,
    type ModuleDiscoveryStatus,
    type ModuleLoader,
    type ModuleManifest,
    type ModuleRequest,
    type ModuleResponse,
} from "./contract";
import { loadExternalModule, loadModuleManifest } from "./manifest";
import { sendModuleRequest } from "./request";

export type ModuleDiscovery = {
    readonly moduleId: string;
    readonly status: ModuleDiscoveryStatus;
    readonly manifest: ModuleManifest | null;
    readonly capabilities: ModuleCapabilities | null;
    readonly entry: string | null;
    readonly reason: string | null;
};

export type ModuleContextValue = {
    readonly orgId: string;
    readonly enabled: boolean;
    readonly discoveries: Readonly<Record<string, ModuleDiscovery>>;
    getDiscovery(moduleId: string): ModuleDiscovery | null;
    refresh(): void;
    request(moduleId: string, request: ModuleRequest): Promise<ModuleResponse>;
    readonly moduleLoader: ModuleLoader;
    openCase(caseId: string): Promise<void>;
    readonly assistantAsk: ModuleAssistantAskFn | undefined;
};

const defaultModuleLoader: ModuleLoader = (entry, assetsPrefix) =>
    loadExternalModule(entry, assetsPrefix);

async function unavailableOpenCase(): Promise<void> {
    throw new ModuleError("open_case_unavailable");
}

const EmptyContext: ModuleContextValue = {
    orgId: "",
    enabled: false,
    discoveries: {},
    getDiscovery: () => null,
    refresh: () => undefined,
    request: async () => {
        throw new ModuleError("disabled");
    },
    moduleLoader: defaultModuleLoader,
    openCase: unavailableOpenCase,
    assistantAsk: undefined,
};

const ModuleContext = createContext<ModuleContextValue>(EmptyContext);

function errorReason(error: unknown): string {
    if (error instanceof ModuleError) return error.code;
    if (error instanceof DOMException && error.name === "AbortError") return "aborted";
    return "unavailable";
}

function idleDiscovery(moduleId: string, status: ModuleDiscoveryStatus): ModuleDiscovery {
    return {
        moduleId,
        status,
        manifest: null,
        capabilities: null,
        entry: null,
        reason: null,
    };
}

export function ModuleProvider({
    orgId,
    moduleLoader = defaultModuleLoader,
    openCase = unavailableOpenCase,
    assistantAsk,
    children,
}: {
    orgId: string;
    moduleLoader?: ModuleLoader;
    openCase?: (caseId: string) => Promise<void>;
    assistantAsk?: ModuleAssistantAskFn;
    children: ReactNode;
}) {
    const config = useUiConfig();
    const configReady = useUiConfigReady();
    const { session, refreshForTab } = useSession();
    const modules = config.modules;
    const [entries, setEntries] = useState<{
        orgId: string | null;
        byId: Record<string, ModuleDiscovery>;
    }>({ orgId: null, byId: {} });
    const [attempt, setAttempt] = useState(0);
    const verifiedRef = useRef<Record<string, string>>({});
    const orgRef = useRef(orgId);
    orgRef.current = orgId;
    const modulesRef = useRef<readonly UiModuleConfig[]>(modules);
    modulesRef.current = modules;

    const member =
        session !== null &&
        session.kind === "human" &&
        session.orgs.some((org) => org.id === orgId);
    const enabled =
        configReady &&
        loginMode(config) === "account" &&
        member &&
        orgId !== "" &&
        modules.length > 0;
    const enabledRef = useRef(enabled);
    enabledRef.current = enabled;
    const refreshForTabRef = useRef(refreshForTab);
    refreshForTabRef.current = refreshForTab;

    const refresh = useCallback(() => setAttempt((current) => current + 1), []);

    useEffect(() => {
        verifiedRef.current = {};
        if (!enabled || modules.length === 0) {
            setEntries({ orgId, byId: {} });
            return;
        }
        const controller = new AbortController();
        let active = true;
        const probing: Record<string, ModuleDiscovery> = {};
        for (const entry of modules) {
            probing[entry.id] = idleDiscovery(entry.id, "probing");
        }
        setEntries({ orgId, byId: probing });
        const update = (entry: ModuleDiscovery): void => {
            if (!active) return;
            setEntries((current) =>
                current.orgId === orgId
                    ? { orgId, byId: { ...current.byId, [entry.moduleId]: entry } }
                    : current,
            );
        };
        void (async () => {
            await Promise.all(
                modules.map(async (moduleConfig) => {
                    try {
                        const manifest = await loadModuleManifest(moduleConfig.assets, {
                            signal: controller.signal,
                        });
                        if (!active) return;
                        const capabilities = await loadModuleCapabilities({
                            api: moduleConfig.api,
                            orgId,
                            getBearer: getToken,
                            refreshForTab: refreshForTabRef.current,
                            signal: controller.signal,
                        });
                        if (!active) return;
                        if (capabilities.status === "disabled") {
                            update({
                                moduleId: moduleConfig.id,
                                status: "disabled",
                                manifest: null,
                                capabilities,
                                entry: null,
                                reason: capabilities.code ?? "disabled",
                            });
                            return;
                        }
                        if (capabilities.status === "denied") {
                            update({
                                moduleId: moduleConfig.id,
                                status: "denied",
                                manifest: null,
                                capabilities,
                                entry: null,
                                reason: capabilities.code ?? "denied",
                            });
                            return;
                        }
                        if (capabilities.status !== "enabled") {
                            update({
                                moduleId: moduleConfig.id,
                                status: "unavailable",
                                manifest: null,
                                capabilities,
                                entry: null,
                                reason: capabilities.code ?? "unavailable",
                            });
                            return;
                        }
                        if (capabilities.abi !== manifest.abi) {
                            update({
                                moduleId: moduleConfig.id,
                                status: "unavailable",
                                manifest: null,
                                capabilities: null,
                                entry: null,
                                reason: "incompatible_abi",
                            });
                            return;
                        }
                        verifiedRef.current[moduleConfig.id] = orgId;
                        update({
                            moduleId: moduleConfig.id,
                            status: "ready",
                            manifest,
                            capabilities,
                            entry: manifest.entry,
                            reason: null,
                        });
                    } catch (error) {
                        if (!active || controller.signal.aborted) return;
                        update({
                            ...idleDiscovery(moduleConfig.id, "unavailable"),
                            reason: errorReason(error),
                        });
                    }
                }),
            );
        })();
        return () => {
            active = false;
            controller.abort();
            verifiedRef.current = {};
        };
    }, [attempt, enabled, modules, orgId]);

    const request = useCallback(
        async (moduleId: string, next: ModuleRequest): Promise<ModuleResponse> => {
            const moduleConfig = modulesRef.current.find((entry) => entry.id === moduleId);
            if (moduleConfig === undefined) throw new ModuleError("unknown_module");
            if (!enabledRef.current) throw new ModuleError("disabled");
            if (verifiedRef.current[moduleId] !== orgRef.current) {
                throw new ModuleError("denied");
            }
            return sendModuleRequest(
                {
                    api: moduleConfig.api,
                    getBearer: getToken,
                    refreshForTab: refreshForTabRef.current,
                },
                next,
            );
        },
        [],
    );

    const discoveries = useMemo(() => {
        const result: Record<string, ModuleDiscovery> = {};
        for (const entry of modules) {
            const stored = entries.orgId === orgId ? entries.byId[entry.id] : undefined;
            result[entry.id] =
                stored ?? idleDiscovery(entry.id, enabled ? "probing" : "disabled");
        }
        return result;
    }, [enabled, entries, modules, orgId]);

    const value = useMemo<ModuleContextValue>(
        () => ({
            orgId,
            enabled,
            discoveries,
            getDiscovery: (moduleId: string) => discoveries[moduleId] ?? null,
            refresh,
            request,
            moduleLoader,
            openCase,
            assistantAsk,
        }),
        [assistantAsk, discoveries, enabled, moduleLoader, openCase, orgId, refresh, request],
    );

    return <ModuleContext.Provider value={value}>{children}</ModuleContext.Provider>;
}

export function useModules(): ModuleContextValue {
    return useContext(ModuleContext);
}
