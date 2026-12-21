import { StrictMode } from "react";
import { createRoot } from "react-dom/client";
import "./tokens-base.css";
import "../../../console/src/styles/tokens.css";
import "./fonts.css";
import "./app.css";
import { applyColorScheme } from "./setup/appearance";
import { LocalServerApp } from "./local-server/LocalServerApp";

applyColorScheme();

const container = document.getElementById("root");

if (container !== null) {
    createRoot(container).render(
        <StrictMode>
            <LocalServerApp />
        </StrictMode>,
    );
}
