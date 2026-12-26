import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { applyBrandIcons } from "./brand";
import { DEFAULT_UI_CONFIG, loadUiConfig, type UiConfig } from "./config";
import { applyServerLocale } from "../i18n";

const UiConfigContext = createContext<UiConfig>(DEFAULT_UI_CONFIG);
const UiConfigReadyContext = createContext(true);

function applyUiConfig(config: UiConfig): void {
    if (typeof document === "undefined") return;
    const style = document.documentElement.style;
    for (const [name, value] of Object.entries(config.theme)) {
        style.setProperty(`--pop-${name}`, value);
        style.setProperty(`--poph-${name}`, value);
    }
}

export function UiConfigProvider({
    children,
    initialConfig = DEFAULT_UI_CONFIG,
}: {
    children: ReactNode;
    initialConfig?: UiConfig;
}) {
    const [config, setConfig] = useState<UiConfig>(initialConfig);
    const [ready, setReady] = useState(false);

    useEffect(() => {
        let cancelled = false;
        loadUiConfig().then((loaded) => {
            if (cancelled) return;
            setConfig(loaded);
            setReady(true);
        });
        return () => {
            cancelled = true;
        };
    }, []);

    useEffect(() => {
        applyUiConfig(config);
    }, [config]);

    useEffect(() => {
        applyBrandIcons(config.logo_url);
    }, [config.logo_url]);

    useEffect(() => {
        applyServerLocale(config.default_locale);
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
