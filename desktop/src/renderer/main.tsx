import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./tokens-base.css";
import "../../../console/src/styles/tokens.css";
import "./fonts.css";
import "./app.css";
import { ConnectPage } from "./ConnectPage";
import { OfflinePage } from "./OfflinePage";

function applyColorScheme(): void {
    if (typeof window.matchMedia !== "function") {
        document.documentElement.dataset.theme = "dark";
        return;
    }
    const query = window.matchMedia("(prefers-color-scheme: light)");
    const apply = (): void => {
        document.documentElement.dataset.theme = query.matches ? "light" : "dark";
    };
    apply();
    if (typeof query.addEventListener === "function") {
        query.addEventListener("change", apply);
    }
}

applyColorScheme();

const container = document.getElementById("root");

if (container !== null) {
    const page = document.body.dataset.page;
    createRoot(container).render(<StrictMode>{page === "offline" ? <OfflinePage /> : <ConnectPage />}</StrictMode>);
}
