import { createRoot } from "react-dom/client";
import type { MascotState } from "../clip";
import "../mascot.css";
import { Lab } from "./Lab";
import { Solo, type SoloState } from "./Solo";
import { renderStrip } from "./strip";

declare global {
    interface Window {
        mascotStrip: typeof renderStrip;
        mascotState: (state: MascotState) => void;
    }
}

const query = new URLSearchParams(window.location.search);
window.mascotStrip = renderStrip;

const root = document.getElementById("root");
if (root !== null && !query.has("strip")) {
    const solo = query.get("solo") as SoloState | null;
    createRoot(root).render(solo === null ? <Lab /> : <Solo state={solo} size={Number(query.get("size") ?? 64)} />);
}
