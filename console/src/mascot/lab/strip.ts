import { Player } from "../player";
import { Rig } from "../rig";
import { clipById } from "./clips";

export type StripRequest = {
    cues: readonly { at: number; clip: string }[];
    size: number;
    from: number;
    to: number;
    step: number;
    columns: number;
    theme: "dark" | "light";
    pad?: number;
    labels?: boolean;
    outro?: number;
};

function seeded(seed: number): () => number {
    let state = seed;
    return () => {
        state = (state * 16807) % 2147483647;
        return state / 2147483647;
    };
}

export function renderStrip(request: StripRequest): void {
    const { cues, size, from, to, step, columns, theme, pad = 0.28, labels = true, outro } = request;
    document.documentElement.dataset["theme"] = theme;
    const cell = Math.round(size * (1 + pad * 2));
    const page = document.createElement("div");
    page.id = "strip";
    page.style.cssText = `display:grid;grid-template-columns:repeat(${columns},${cell}px);width:max-content;gap:1px;background:${theme === "dark" ? "#33383d" : "#aab3bb"}`;
    document.body.replaceChildren(page);
    document.body.style.margin = "0";

    const stage = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    stage.setAttribute("width", String(size));
    stage.setAttribute("height", String(size));
    const player = new Player(new Rig(stage, size), { random: seeded(7) });
    const tick = 1000 / 60;
    let next = from;
    const queue = [...cues];
    for (let now = 0; now <= to + 1; now += tick) {
        while (queue[0] !== undefined && queue[0].at <= now) player.play(clipById((queue.shift() as { clip: string }).clip));
        if (outro !== undefined && now >= outro) player.finish();
        player.advance(tick);
        if (now + tick / 2 < next) continue;
        next += step;
        const frame = document.createElement("div");
        frame.className = "mascot";
        frame.style.cssText = `position:relative;box-sizing:border-box;width:${cell}px;height:${cell}px;padding:${Math.round(size * pad)}px;overflow:hidden;background:${theme === "dark" ? "#151719" : "#e4e9ed"}`;
        const copy = stage.cloneNode(true) as SVGSVGElement;
        frame.appendChild(copy);
        if (labels) {
            const label = document.createElement("span");
            label.textContent = String(Math.round(now));
            label.style.cssText = "position:absolute;left:3px;top:2px;font:9px/10px monospace;color:#8b97a1";
            frame.appendChild(label);
        }
        page.appendChild(frame);
    }
}
