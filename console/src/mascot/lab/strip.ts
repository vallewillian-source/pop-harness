import { Painter } from "../canvas";
import { frameFor, viewBoxFor } from "../figure";
import { Player } from "../player";
import { Rig } from "../rig";
import { seeded } from "../testing";
import { clipById } from "./clips";

export type StripRequest = {
    cues: readonly { at: number; clip: string }[];
    size: number;
    from: number;
    to: number;
    step: number;
    columns: number;
    theme: "dark" | "light";
    labels?: boolean;
    finishAt?: number;
    title?: string;
    vector?: boolean;
};

export type StripReport = { spill: number; prop: string };

export function renderStrip(request: StripRequest): StripReport {
    const { cues, size, from, to, step, columns, theme, labels = true, finishAt } = request;
    const [left, top, right, bottom] = frameFor(size);
    const [viewLeft, viewTop, side] = viewBoxFor(size).split(" ").map(Number) as [number, number, number];
    const unit = size / side;
    const width = Math.round((right - left) * unit);
    const height = Math.round((bottom - top) * unit);
    const page = document.createElement("div");
    page.className = "strip";
    page.dataset["theme"] = theme;
    page.style.cssText = `display:grid;grid-template-columns:repeat(${columns},${width}px);width:max-content;gap:1px;background:${theme === "dark" ? "#33383d" : "#aab3bb"}`;
    document.body.style.cssText = "margin:0;padding:0;background:#000";
    document.body.appendChild(page);

    const stage = document.createElementNS("http://www.w3.org/2000/svg", "svg");
    stage.setAttribute("width", String(size));
    stage.setAttribute("height", String(size));
    const player = new Player(new Rig(stage, size), { random: seeded(7) });
    const tick = 1000 / 60;
    let next = from;
    const queue = [...cues];
    for (let now = 0; now <= to + 1; now += tick) {
        while (queue[0] !== undefined && queue[0].at <= now) player.play(clipById((queue.shift() as { clip: string }).clip));
        if (finishAt !== undefined && now >= finishAt) player.finish();
        player.advance(tick);
        if (now + tick / 2 < next) continue;
        next += step;
        const frame = document.createElement("div");
        frame.className = "mascot";
        frame.style.cssText = `position:relative;display:block;width:${width}px;height:${height}px;overflow:hidden;background:${theme === "dark" ? "#151719" : "#e4e9ed"}`;
        const place = `position:absolute;width:${size}px;height:${size}px;left:${(viewLeft - left) * unit}px;top:${(viewTop - top) * unit}px`;
        page.appendChild(frame);
        if (request.vector === true) {
            const copy = stage.cloneNode(true) as SVGSVGElement;
            copy.style.cssText = place;
            frame.appendChild(copy);
        } else {
            const seat = document.createElement("span");
            const canvas = document.createElement("canvas");
            seat.style.cssText = place;
            canvas.className = "mascot-stage";
            seat.appendChild(canvas);
            frame.appendChild(seat);
            const painter = new Painter(canvas, stage, size);
            painter.paint();
            painter.destroy();
        }
        if (labels) {
            const label = document.createElement("span");
            label.textContent = String(Math.round(now));
            label.style.cssText = "position:absolute;left:3px;top:2px;font:9px/10px monospace;color:#8b97a1";
            frame.appendChild(label);
        }
    }
    return { spill: Math.round(player.spill.amount), prop: `${player.spill.prop} at ${player.spill.at}` };
}
