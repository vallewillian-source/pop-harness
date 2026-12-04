import { createContext, useContext, useEffect, useState, type ReactNode } from "react";
import { DEFAULT_UI_CONFIG, loadUiConfig, type UiConfig } from "./config";

const UiConfigContext = createContext<UiConfig>(DEFAULT_UI_CONFIG);

function applyUiConfig(config: UiConfig): void {
    if (typeof document === "undefined") return;
    document.title = `${config.product_name} — Console`;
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

    useEffect(() => {
        let cancelled = false;
        loadUiConfig().then((loaded) => {
            if (!cancelled) setConfig(loaded);
        });
        return () => {
            cancelled = true;
        };
    }, []);

    useEffect(() => {
        applyUiConfig(config);
    }, [config]);

    return <UiConfigContext.Provider value={config}>{children}</UiConfigContext.Provider>;
}

export function useUiConfig(): UiConfig {
    return useContext(UiConfigContext);
}
