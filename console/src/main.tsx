
import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import { BrowserRouter } from "react-router-dom";
import "@sofacoding/sofa-ui/styles.css";
import "./styles/tokens.css";
import "./main.css";
import "./styles/relayout.css";
import { App } from "./App";
import { registerServiceWorker } from "./api/push";
import { I18nProvider } from "./i18n";
import { SessionProvider } from "./session/Session";
import { ThemeProvider } from "./ui/theme";
import { UiConfigProvider } from "./ui/UiConfigProvider";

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
                            <App />
                        </SessionProvider>
                    </UiConfigProvider>
                </I18nProvider>
            </BrowserRouter>
        </ThemeProvider>
    </StrictMode>,
);
