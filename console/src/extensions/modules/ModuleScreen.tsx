import { useEffect, useMemo, useRef, useState } from "react";
import { useLocation, useNavigate, useParams } from "react-router-dom";
import { SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { useTheme } from "../../ui/theme";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { PageHeader } from "../../ui/PageHeader";
import { createModuleAssistant } from "./assistant";
import {
    ModuleError,
    type ModuleHandle,
    type ModuleHost,
    type ModuleRequest,
    type ModuleResponse,
} from "./contract";
import { safeDecode } from "./manifest";
import { useModules } from "./ModuleProvider";

export type ModuleScreenMessages = {
    loading: string;
    unavailable: string;
    denied: string;
    disabled: string;
    mountError: string;
    retry: string;
};

export const DEFAULT_MODULE_MESSAGES: ModuleScreenMessages = {
    loading: "Loading…",
    unavailable: "This module is not available for this organization.",
    denied: "You do not have access to this module in this organization.",
    disabled: "This module is not enabled in this installation.",
    mountError: "This module could not be opened. Try again later.",
    retry: "Try again",
};

export function modulePathBelowRoute(pathname: string, orgId: string, route: string): string {
    const base = `/orgs/${encodeURIComponent(orgId)}/${route}`;
    if (pathname === base || pathname === `${base}/`) return "/";
    if (!pathname.startsWith(`${base}/`)) return "/";
    return pathname.slice(base.length);
}

export function moduleNavigateTarget(orgId: string, route: string, to: string): string {
    if (
        typeof to !== "string" ||
        !to.startsWith("/") ||
        to.startsWith("//") ||
        to.includes("\\") ||
        to.includes("#")
    ) {
        throw new ModuleError("path_denied");
    }
    const pathPart = to.split("?")[0] ?? "";
    const segments = pathPart
        .split("/")
        .filter((segment) => segment !== "")
        .map(safeDecode);
    if (segments.includes("..") || segments.includes(".")) {
        throw new ModuleError("path_denied");
    }
    const base = `/orgs/${encodeURIComponent(orgId)}/${route}`;
    return to === "/" ? base : `${base}${to}`;
}

function ModuleFallback({
    title,
    message,
    state,
    moduleId,
    retry,
    messages,
}: {
    title: string;
    message: string;
    state: string;
    moduleId: string;
    retry?: () => void;
    messages: ModuleScreenMessages;
}) {
    return (
        <section
            className="poph-module"
            data-module-id={moduleId}
            data-module-state={state}
        >
            <PageHeader title={title} />
            <div className="poph-module__state">
                <p className="poph-module__message">{message}</p>
                {retry !== undefined && (
                    <SofaButton variant="subtle" onClick={retry}>
                        {messages.retry}
                    </SofaButton>
                )}
            </div>
        </section>
    );
}

export function ModuleScreen({
    moduleId,
    messages: overrides,
}: {
    moduleId: string;
    messages?: Partial<ModuleScreenMessages>;
}) {
    const messages = { ...DEFAULT_MODULE_MESSAGES, ...overrides };
    const { orgId = "" } = useParams();
    const location = useLocation();
    const navigate = useNavigate();
    const { locale } = useI18n();
    const { theme } = useTheme();
    const config = useUiConfig();
    const hostContext = useModules();
    const [loadError, setLoadError] = useState(false);
    const [loadAttempt, setLoadAttempt] = useState(0);
    const [mounted, setMounted] = useState(false);
    const mountElement = useRef<HTMLDivElement>(null);
    const handle = useRef<ModuleHandle | null>(null);

    const moduleConfig = config.modules.find((entry) => entry.id === moduleId);
    const discovery = hostContext.getDiscovery(moduleId);
    const title =
        moduleConfig?.label[locale] ?? moduleConfig?.label["en-US"] ?? moduleId;

    const assistant = useMemo(
        () =>
            hostContext.assistantAsk === undefined
                ? undefined
                : createModuleAssistant(hostContext.assistantAsk),
        [hostContext.assistantAsk],
    );

    const host = useMemo<ModuleHost>(() => {
        const request = (next: ModuleRequest): Promise<ModuleResponse> =>
            hostContext.request(moduleId, next);
        return {
            orgId,
            locale,
            theme,
            path:
                moduleConfig === undefined
                    ? "/"
                    : modulePathBelowRoute(location.pathname, orgId, moduleConfig.route),
            search: location.search,
            navigate(to: string) {
                if (moduleConfig === undefined) throw new ModuleError("path_denied");
                navigate(moduleNavigateTarget(orgId, moduleConfig.route, to));
            },
            request,
            openCase: (caseId: string) => hostContext.openCase(caseId),
            ...(assistant === undefined ? {} : { assistant }),
        };
    }, [
        assistant,
        hostContext,
        locale,
        location.pathname,
        location.search,
        moduleConfig,
        moduleId,
        navigate,
        orgId,
        theme,
    ]);
    const hostRef = useRef(host);
    hostRef.current = host;

    useEffect(() => {
        handle.current?.update(host);
    }, [host]);

    const entry = discovery?.entry ?? null;
    const status = discovery?.status ?? "unavailable";
    const moduleLoader = hostContext.moduleLoader;
    useEffect(() => {
        if (status !== "ready" || entry === null || moduleConfig === undefined) {
            setMounted(false);
            return;
        }
        let active = true;
        setLoadError(false);
        setMounted(false);
        void moduleLoader(entry, moduleConfig.assets)
            .then((loaded) => {
                if (!active || mountElement.current === null) return;
                try {
                    handle.current = loaded.mount(mountElement.current, hostRef.current);
                    setMounted(true);
                } catch {
                    if (active) setLoadError(true);
                }
            })
            .catch(() => {
                if (active) setLoadError(true);
            });
        return () => {
            active = false;
            handle.current?.unmount();
            handle.current = null;
        };
    }, [entry, loadAttempt, moduleConfig, moduleLoader, status]);

    if (status === "disabled") {
        return (
            <ModuleFallback
                title={title}
                message={messages.disabled}
                state="disabled"
                moduleId={moduleId}
                messages={messages}
            />
        );
    }
    if (status === "probing") {
        return (
            <ModuleFallback
                title={title}
                message={messages.loading}
                state="loading"
                moduleId={moduleId}
                messages={messages}
            />
        );
    }
    if (status === "denied") {
        return (
            <ModuleFallback
                title={title}
                message={messages.denied}
                state="denied"
                moduleId={moduleId}
                retry={hostContext.refresh}
                messages={messages}
            />
        );
    }
    if (status !== "ready") {
        return (
            <ModuleFallback
                title={title}
                message={messages.unavailable}
                state="unavailable"
                moduleId={moduleId}
                retry={hostContext.refresh}
                messages={messages}
            />
        );
    }
    if (loadError) {
        return (
            <ModuleFallback
                title={title}
                message={messages.mountError}
                state="mount-error"
                moduleId={moduleId}
                retry={() => {
                    setLoadError(false);
                    setLoadAttempt((current) => current + 1);
                }}
                messages={messages}
            />
        );
    }
    return (
        <section
            className="poph-module"
            data-module-id={moduleId}
            data-module-state="ready"
            aria-busy={!mounted}
        >
            {!mounted && (
                <p className="poph-module__loading">{messages.loading}</p>
            )}
            <div
                ref={mountElement}
                className="poph-module__mount"
                data-module-host={orgId}
            />
        </section>
    );
}
