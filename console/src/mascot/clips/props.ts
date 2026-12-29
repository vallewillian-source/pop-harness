import { clamp } from "../ease";
import { registerProp } from "../props";
import { scribbleLength, scribblePath } from "./shapes";

const part = (node: SVGGElement, name: string) => node.querySelector<SVGElement>(`[data-part="${name}"]`);

registerProp("note", {
    layer: "front",
    box: [-14, -28, 24, 21],
    draw: () =>
        `<path class="mascot-line-main" stroke-width="7" d="M7 9V-24Q9 -14 20 -11"/><ellipse class="mascot-main" cx="-1" cy="10" rx="11.5" ry="9" transform="rotate(-20 -1 10)"/>`,
});

registerProp("notes", {
    layer: "front",
    box: [-29, -30, 23, 25],
    draw: () =>
        `<path class="mascot-line-main" stroke-width="7" d="M-8 12V-17L18 -23V6"/><path class="mascot-line-main" stroke-width="10" d="M-8 -14L18 -20"/><ellipse class="mascot-main" cx="-16" cy="13" rx="11" ry="8.6" transform="rotate(-20 -16 13)"/><ellipse class="mascot-main" cx="10" cy="7" rx="11" ry="8.6" transform="rotate(-20 10 7)"/>`,
});

registerProp("dot", {
    layer: "front",
    box: [-11, -11, 11, 11],
    draw: () => `<circle class="mascot-main" r="11"/>`,
});

registerProp("bulb", {
    layer: "front",
    box: (level) => (level > 1 ? [-53, -77, 53, 20] : [-27, -54, 27, 20]),
    draw: (detailed) =>
        `<g data-part="rays" opacity="0"><path class="mascot-line-lit" stroke-width="6" d="M-38 -26L-49 -30M-27 -51L-34 -61M0 -61V-73M27 -51L34 -61M38 -26L49 -30"/></g><path class="mascot-glass" d="M-26 -27A26 26 0 1 1 26 -27C26 -14 13 -9 12 2H-12C-13 -9 -26 -14 -26 -27Z"/><path data-part="lit" opacity="0" class="mascot-lit" d="M-26 -27A26 26 0 1 1 26 -27C26 -14 13 -9 12 2H-12C-13 -9 -26 -14 -26 -27Z"/>${detailed ? `<path data-part="wire" fill="none" stroke="#6a7680" stroke-width="4" stroke-linecap="round" stroke-linejoin="round" d="M-7 0L-10 -21L0 -14L10 -21L7 0"/>` : ""}<rect class="mascot-shade" x="-12" y="4" width="24" height="7" rx="3.5"/><rect class="mascot-shade" x="-9" y="13" width="18" height="7" rx="3.5"/>`,
    level: (node, value) => {
        part(node, "lit")?.setAttribute("opacity", String(clamp(value)));
        part(node, "wire")?.setAttribute("stroke", value > 0.5 ? "#c98508" : "#6a7680");
        const rays = part(node, "rays");
        const spread = clamp(value - 1);
        rays?.setAttribute("opacity", spread > 0 ? "1" : "0");
        rays?.setAttribute("transform", `translate(0 -27) scale(${0.72 + 0.28 * spread}) translate(0 27)`);
    },
});

registerProp("pencil", {
    layer: "front",
    box: [-16, -116, 16, 0],
    draw: (detailed) =>
        `<g${detailed ? "" : ` transform="scale(1.4 1.08)"`}><path fill="#f0d3a4" d="M0 0L-11 -25H11Z"/><path class="mascot-dark" d="M0 0L-4.6 -10.5H4.6Z"/><path class="mascot-shade" d="M-11 -25L-5.5 -29L0 -25L5.5 -29L11 -25V-86H-11Z"/>${detailed ? `<path class="mascot-main" d="M-3.8 -26.4L0 -25L3.8 -26.4V-86H-3.8Z"/>` : ""}<rect class="mascot-paper" x="-11.5" y="-93" width="23" height="9"/><path fill="#e98a7a" d="M-11 -92V-99Q-11 -107 -3 -107H3Q11 -107 11 -99V-92Z"/></g>`,
});

const SCRIBBLE_LENGTH = scribbleLength();

registerProp("scribble", {
    layer: "front",
    box: [-4, -14, 132, 14],
    leave: "fade",
    draw: () =>
        `<path data-part="stroke" class="mascot-line-main" stroke-width="7" stroke-dasharray="0 999" d="${scribblePath()}"/>`,
    level: (node, value) => {
        const stroke = part(node, "stroke");
        const length = clamp(value) * SCRIBBLE_LENGTH;
        stroke?.setAttribute("stroke-dasharray", `${length.toFixed(1)} 999`);
        stroke?.setAttribute("visibility", length < 1.5 ? "hidden" : "visible");
    },
});

registerProp("word", {
    layer: "front",
    box: (level) => [-7.5, -7.5, level + 7.5, 7.5],
    leave: "fade",
    draw: (detailed) =>
        `<path data-part="bar" class="mascot-line-main" stroke-width="${detailed ? 13 : 15}" d="M0 0h.01"/>`,
    level: (node, value) => part(node, "bar")?.setAttribute("d", `M0 0h${Math.max(0.01, value).toFixed(1)}`),
});

registerProp("magnifier", {
    layer: "front",
    box: [-44, -44, 70, 80],
    lens: { radius: 37, zoom: 0.72, compact: 0.34 },
    under: () => `<circle class="mascot-lens" r="35"/>`,
    draw: (detailed) =>
        `<g transform="rotate(-40)"><rect class="mascot-shade" x="-5.5" y="38" width="11" height="17"/><rect class="mascot-dark" x="-9" y="50" width="18" height="46" rx="8"/>${detailed ? `<rect class="mascot-shade" x="-9" y="55" width="18" height="5"/>` : ""}</g><circle r="37" class="mascot-line-dark" stroke-width="13"/><circle r="37" class="mascot-line-ring" stroke-width="7.5"/>${detailed ? `<path fill="none" stroke="#fff" stroke-width="5" stroke-linecap="round" d="M-25 -8A26 26 0 0 1 -11 -23.5"/><circle cx="-6" cy="-6" r="4.5" fill="#fff"/>` : `<circle cx="-6" cy="-7" r="6" fill="#fff"/>`}`,
});

const FRAME = "M-59 0a25 25 0 1 0 50 0a25 25 0 1 0 -50 0M9 0a25 25 0 1 0 50 0a25 25 0 1 0 -50 0M-9.5 -4Q0 -11 9.5 -4";

registerProp("glasses", {
    layer: "front",
    box: [-65, -31, 65, 31],
    under: () => `<circle class="mascot-lens" cx="-34" r="25"/><circle class="mascot-lens" cx="34" r="25"/>`,
    draw: (detailed) =>
        `<path class="mascot-line-dark" stroke-width="${detailed ? 10 : 11}" d="${FRAME}"/><path class="mascot-line-ring" stroke-width="${detailed ? 4 : 3.4}" d="${FRAME}"/>`,
});

registerProp("drop", {
    layer: "front",
    box: [-11, -17, 11, 17],
    draw: () => `<path class="mascot-drop" d="M0 -17C6 -7 11 -1 11 6A11 11 0 0 1 -11 6C-11 -1 -6 -7 0 -17Z"/>`,
});
