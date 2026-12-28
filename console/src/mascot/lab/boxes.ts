import { propBox, propKinds, propShape, type Box } from "../props";
import "./clips";

const NS = "http://www.w3.org/2000/svg";

function drawn(root: SVGGElement): Box {
    const box: [number, number, number, number] = [Infinity, Infinity, -Infinity, -Infinity];
    const home = (root.getCTM() as DOMMatrix).inverse();
    for (const node of root.querySelectorAll<SVGGraphicsElement>("path,rect,circle,ellipse")) {
        const style = getComputedStyle(node);
        if (style.visibility === "hidden" || style.display === "none" || Number(node.getAttribute("opacity") ?? 1) === 0) continue;
        if (Number((node.parentNode as Element).getAttribute("opacity") ?? 1) === 0) continue;
        const bounds = node.getBBox();
        if (bounds.width === 0 && bounds.height === 0) continue;
        const edge = style.stroke === "none" ? 0 : Number.parseFloat(style.strokeWidth) / 2;
        const matrix = home.multiply(node.getCTM() as DOMMatrix);
        for (const x of [bounds.x - edge, bounds.x + bounds.width + edge]) {
            for (const y of [bounds.y - edge, bounds.y + bounds.height + edge]) {
                const point = new DOMPoint(x, y).matrixTransform(matrix);
                box[0] = Math.min(box[0], point.x);
                box[1] = Math.min(box[1], point.y);
                box[2] = Math.max(box[2], point.x);
                box[3] = Math.max(box[3], point.y);
            }
        }
    }
    return box;
}

export function checkBoxes(levels: readonly number[] = [0, 0.25, 0.5, 0.75, 1, 1.5, 2, 3, 4, 5, 6]): string[] {
    const svg = document.createElementNS(NS, "svg");
    svg.setAttribute("viewBox", "-400 -400 800 800");
    svg.setAttribute("width", "800");
    svg.setAttribute("height", "800");
    const holder = document.createElement("div");
    holder.className = "mascot";
    holder.appendChild(svg);
    document.body.appendChild(holder);
    const wrong: string[] = [];
    for (const kind of propKinds()) {
        const shape = propShape(kind);
        for (const detailed of [true, false]) {
            const node = document.createElementNS(NS, "g");
            node.innerHTML = shape.draw(detailed);
            svg.appendChild(node);
            for (const level of shape.level === undefined ? [0] : levels) {
                shape.level?.(node, level);
                const real = drawn(node);
                const box = propBox(shape, level);
                const over = Math.max(box[0] - real[0], box[1] - real[1], real[2] - box[2], real[3] - box[3]);
                if (over > 1.5) {
                    wrong.push(`${kind} ${detailed ? "full" : "compact"} level ${level}: over by ${over.toFixed(1)}, drawn ${real.map(Math.round).join(" ")}`);
                }
            }
            node.remove();
        }
    }
    holder.remove();
    return wrong;
}
