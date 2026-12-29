import { createRoot } from "react-dom/client";
import { mascotLab } from "../../i18n/pt-BR/mascotLab";
import type { MascotState } from "../clip";
import "../mascot.css";
import { checkBoxes } from "./boxes";
import { CLIPS, clipById } from "./clips";
import { Lab, SoloClips } from "./Lab";
import { Solo, type SoloState } from "./Solo";
import { renderStrip } from "./strip";

declare global {
    interface Window {
        mascotStrip: typeof renderStrip;
        mascotBoxes: typeof checkBoxes;
        mascotIds: readonly string[];
        mascotLength: (id: string) => number;
        mascotState: (state: MascotState) => void;
    }
}

const query = new URLSearchParams(window.location.search);
window.mascotStrip = renderStrip;
window.mascotBoxes = checkBoxes;
window.mascotIds = CLIPS.map((clip) => clip.id);
window.mascotLength = (id) => clipById(id).duration;

document.title = mascotLab.title;
const root = document.getElementById("root");
const size = Number(query.get("size") ?? 64);
const solo = query.get("solo") as SoloState | null;
const clips = query.get("clips");

function page() {
    if (clips !== null) return <SoloClips clips={clips.split(",").map(clipById)} size={size} />;
    return solo === null ? <Lab /> : <Solo state={solo} size={size} />;
}

if (root !== null && !query.has("strip")) createRoot(root).render(page());
