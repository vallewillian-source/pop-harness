
import { StrictMode, useMemo, type ReactNode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import "@sofacoding/sofa-ui/styles.css";
import "./styles/tokens.css";
import "./main.css";
import "./styles/relayout.css";
import { App } from "./App";
import "./styles/claro-v2-surfaces.css";
import { registerServiceWorker } from "./api/push";
import { I18nProvider, useLocale } from "./i18n";
import { SessionProvider, useSession } from "./session/Session";
import { ThemeProvider } from "./ui/theme";
import { UiConfigProvider } from "./ui/UiConfigProvider";
import { createExtensionRegistry, ExtensionProvider } from "./extensions/registry";
import { registerDirectoryExtension } from "./extensions/directory";

function ConsoleExtensions({ children }: { children: ReactNode }) {
    const locale = useLocale();
    const { session } = useSession();
    const registry = useMemo(
        () => registerDirectoryExtension(createExtensionRegistry(), locale).build(),
        [locale],
    );
    return (
        <ExtensionProvider
            registry={registry}
            humanSession={session?.kind === "human"}
        >
            {children}
        </ExtensionProvider>
    );
}

const root = document.getElementById("root");
if (!root) {
    throw new Error("elemento #root ausente no index.html");
}

void registerServiceWorker().catch(() => undefined);

createRoot(root).render(
    <StrictMode>
        <ThemeProvider>
            <BrowserRouter>
                <I18nProvider>
                    <UiConfigProvider>
                        <SessionProvider>
                            <ConsoleExtensions>
                                <App />
                            </ConsoleExtensions>
                        </SessionProvider>
                    </UiConfigProvider>
                </I18nProvider>
            </BrowserRouter>
        </ThemeProvider>
    </StrictMode>,
);
