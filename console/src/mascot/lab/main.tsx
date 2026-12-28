import "../mascot.css";
import { renderStrip } from "./strip";

declare global {
    interface Window {
        mascotStrip: typeof renderStrip;
    }
}

window.mascotStrip = renderStrip;
