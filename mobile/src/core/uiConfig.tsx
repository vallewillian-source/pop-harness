import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { platform } from "@console/platform";
import { DEFAULT_UI_CONFIG, loadUiConfig, type UiConfig } from "@console/ui/config";
import { applyDefaultLocale } from "../i18n/index";

const UiConfigContext = createContext<UiConfig>(DEFAULT_UI_CONFIG);
const UiConfigReadyContext = createContext(true);

export type UiConfigFetcher = typeof fetch;

export function platformUiConfigFetcher(input: RequestInfo | URL, init?: RequestInit): Promise<Response> {
    const base = platform().apiBase;
    if (typeof input === "string" && base !== "" && input.startsWith("/")) {
        return platform().fetch(`${base}${input}`, init);
    }
    return platform().fetch(input, init);
}

export function UiConfigProvider({
    children,
    initialConfig = DEFAULT_UI_CONFIG,
    fetcher = platformUiConfigFetcher as UiConfigFetcher,
}: {
    children: ReactNode;
    initialConfig?: UiConfig;
    fetcher?: UiConfigFetcher;
}) {
    const [config, setConfig] = useState<UiConfig>(initialConfig);
    const [ready, setReady] = useState(false);

    useEffect(() => {
        let cancelled = false;
        loadUiConfig(fetcher).then((loaded) => {
            if (cancelled) return;
            setConfig(loaded);
            setReady(true);
        });
        return () => {
            cancelled = true;
        };
    }, [fetcher]);

    useEffect(() => {
        applyDefaultLocale(config.default_locale);
    }, [config.default_locale]);

    return (
        <UiConfigReadyContext.Provider value={ready}>
            <UiConfigContext.Provider value={config}>{children}</UiConfigContext.Provider>
        </UiConfigReadyContext.Provider>
    );
}

export function useUiConfig(): UiConfig {
    return useContext(UiConfigContext);
}

export function useUiConfigReady(): boolean {
    return useContext(UiConfigReadyContext);
}
