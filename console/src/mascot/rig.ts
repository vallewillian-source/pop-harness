import { clamp, mix } from "./ease";
import { featureScale, frameFor, viewBoxFor } from "./figure";
import { AMBER_BASE, AMBER_TOP, BODY, EYE, INK, REST_BODY, bodyPath } from "./geometry";
import { COMPACT_LIMIT } from "./limits";
import { C, type PoseBuffer } from "./pose";
import { propShape, type Box, type PropShape } from "./props";

const NS = "http://www.w3.org/2000/svg";
const FLATTEN = 0.55;
let serial = 0;

export type Matrix = [number, number, number, number, number, number];

const r2 = (value: number) => Math.round(value * 100) / 100;
const r4 = (value: number) => Math.round(value * 10000) / 10000;

function make<K extends keyof SVGElementTagNameMap>(
    name: K,
    attributes: Record<string, string>,
    parent: Element,
): SVGElementTagNameMap[K] {
    const node = document.createElementNS(NS, name);
    for (const [key, value] of Object.entries(attributes)) node.setAttribute(key, value);
    parent.appendChild(node);
    return node;
}

class Cell {
    private last = "";
    constructor(
        private readonly node: Element,
        private readonly name: string,
    ) {}
    set(value: string): void {
        if (value === this.last) return;
        this.last = value;
        this.node.setAttribute(this.name, value);
    }
}

export class PropView {
    readonly shape: PropShape;
    private readonly nodes: SVGGElement[] = [];
    private readonly transforms: Cell[];
    private readonly opacities: Cell[];
    private level = -1;
    private hidden = false;

    constructor(kind: string, layers: { back: SVGGElement; under: SVGGElement; front: SVGGElement }, detailed: boolean) {
        this.shape = propShape(kind);
        const main = make("g", { "data-prop": kind }, this.shape.layer === "back" ? layers.back : layers.front);
        main.innerHTML = this.shape.draw(detailed);
        this.nodes.push(main);
        if (this.shape.under !== undefined) {
            const under = make("g", {}, layers.under);
            under.innerHTML = this.shape.under(detailed);
            this.nodes.push(under);
        }
        this.transforms = this.nodes.map((node) => new Cell(node, "transform"));
        this.opacities = this.nodes.map((node) => new Cell(node, "opacity"));
    }

    place(x: number, y: number, rot: number, k: number, stretch: number, show: number, level: number): void {
        const visible = show > 0.004 && k > 0.004;
        if (!visible) {
            if (!this.hidden) for (const node of this.nodes) node.setAttribute("display", "none");
            this.hidden = true;
            return;
        }
        if (this.hidden) for (const node of this.nodes) node.removeAttribute("display");
        this.hidden = false;
        const transform = `translate(${r2(x)} ${r2(y)}) rotate(${r2(rot)}) scale(${r4(k / stretch)} ${r4(k * stretch)})`;
        for (const cell of this.transforms) cell.set(transform);
        for (const cell of this.opacities) cell.set(String(r2(clamp(show))));
        const rounded = r4(level);
        if (rounded !== this.level && this.shape.level !== undefined) {
            this.level = rounded;
            this.shape.level(this.nodes[0] as SVGGElement, rounded);
        }
    }

    remove(): void {
        for (const node of this.nodes) node.remove();
    }
}

export class Rig {
    readonly detailed: boolean;
    readonly pixels: number;
    readonly frame: Box;
    readonly matrix: Matrix = [1, 0, 0, 1, 0, 0];
    private readonly features: number;
    private readonly layers: { back: SVGGElement; under: SVGGElement; front: SVGGElement };
    private readonly nodes: Element[];
    private readonly body: Cell;
    private readonly shape: Cell;
    private readonly face: Cell;
    private readonly veil: Cell;
    private readonly eyes: { place: Cell; path: Cell; width: Cell }[];
    private readonly mouth: Cell;
    private readonly ground: Cell;
    private readonly groundShow: Cell;
    private bend = 0;
    private readonly bendStep: number;

    constructor(
        readonly svg: SVGSVGElement,
        size: number,
    ) {
        serial += 1;
        const gradient = `mascot-amber-${serial}`;
        this.detailed = size > COMPACT_LIMIT;
        this.features = featureScale(size);
        this.pixels = size / Number(viewBoxFor(size).split(" ")[2]);
        this.frame = frameFor(size);
        svg.setAttribute("viewBox", viewBoxFor(size));
        this.bendStep = 0.12 / this.pixels;
        const defs = make("defs", {}, svg);
        const paint = make(
            "linearGradient",
            { id: gradient, gradientUnits: "userSpaceOnUse", x1: "0", y1: "-80", x2: "0", y2: "93" },
            defs,
        );
        make("stop", { offset: "0", "stop-color": AMBER_TOP }, paint);
        make("stop", { offset: "1", "stop-color": AMBER_BASE }, paint);
        const ground = make("ellipse", { class: "mascot-ground", cy: "92", rx: "78", ry: "6", opacity: "0" }, svg);
        const back = make("g", { "data-layer": "back" }, svg);
        const body = make("g", {}, svg);
        const shape = make("path", { d: REST_BODY, fill: `url(#${gradient})` }, body);
        const under = make("g", { "data-layer": "under" }, svg);
        const face = make(
            "g",
            { fill: "none", stroke: INK, "stroke-linecap": "round", "stroke-linejoin": "round" },
            svg,
        );
        this.eyes = [0, 1].map(() => {
            const eye = make("g", {}, face);
            const path = make("path", {}, eye);
            return { place: new Cell(eye, "transform"), path: new Cell(path, "d"), width: new Cell(path, "stroke-width") };
        });
        const mouth = make("path", { fill: INK, "stroke-width": String(r2(10 * this.features)) }, face);
        const front = make("g", { "data-layer": "front" }, svg);
        this.layers = { back, under, front };
        this.nodes = [defs, ground, back, body, under, face, front];
        this.body = new Cell(body, "transform");
        this.shape = new Cell(shape, "d");
        this.face = new Cell(face, "transform");
        this.veil = new Cell(face, "opacity");
        this.veil.set("1");
        this.mouth = new Cell(mouth, "d");
        this.ground = new Cell(ground, "transform");
        this.groundShow = new Cell(ground, "opacity");
    }

    prop(kind: string): PropView {
        return new PropView(kind, this.layers, this.detailed);
    }

    solve(pose: PoseBuffer): void {
        const angle = ((pose[C.rot] as number) * Math.PI) / 180;
        const lean = Math.tan(((pose[C.skew] as number) * Math.PI) / 180);
        const k = pose[C.k] as number;
        const sy = Math.max(0.3, pose[C.sy] as number);
        const cos = Math.cos(angle);
        const sin = Math.sin(angle);
        const sx = (k / sy) * Math.max(0.06, pose[C.wide] as number);
        const ky = k * sy;
        const m = this.matrix;
        m[0] = cos * sx;
        m[1] = sin * sx;
        m[2] = (-cos * lean - sin) * ky;
        m[3] = (-sin * lean + cos) * ky;
        m[4] = (pose[C.x] as number) - m[2] * BODY.base;
        m[5] = (pose[C.y] as number) + BODY.base - m[3] * BODY.base;
    }

    write(pose: PoseBuffer, lead: { x: number; y: number }, eyeShift: Float64Array): void {
        const m = this.matrix;
        const head = `matrix(${r4(m[0])} ${r4(m[1])} ${r4(m[2])} ${r4(m[3])} `;
        this.body.set(`${head}${r2(m[4])} ${r2(m[5])})`);
        const bend = r2(pose[C.tail] as number);
        if (Math.abs(bend - this.bend) > this.bendStep || (bend === 0 && this.bend !== 0)) {
            this.bend = bend;
            this.shape.set(bodyPath(bend));
        }
        const dx = pose[C.dx] as number;
        const dy = pose[C.dy] as number;
        this.face.set(`${head}${r2(m[0] * dx + m[2] * dy + m[4])} ${r2(m[1] * dx + m[3] * dy + m[5])})`);
        this.veil.set(String(r2(clamp(pose[C.veil] as number))));
        this.eye(0, -EYE.spread, pose[C.arcL] as number, pose[C.sizeL] as number, pose, lead, eyeShift);
        this.eye(1, EYE.spread, pose[C.arcR] as number, pose[C.sizeR] as number, pose, lead, eyeShift);

        const w = Math.max(0.5, pose[C.mw] as number);
        const up = pose[C.m1] as number;
        const down = pose[C.m2] as number;
        const mx = (pose[C.mx] as number) + lead.x * 0.25;
        const my = pose[C.my] as number;
        const wide = w * mix(0.6, 0.98, clamp((down - up) / 36));
        this.mouth.set(
            `M${r2(mx - w)} ${r2(my)}C${r2(mx - w * 0.6)} ${r2(my + up)} ${r2(mx + w * 0.6)} ${r2(my + up)} ${r2(mx + w)} ${r2(my)}C${r2(mx + wide)} ${r2(my + down)} ${r2(mx - wide)} ${r2(my + down)} ${r2(mx - w)} ${r2(my)}Z`,
        );
        const ground = clamp(pose[C.ground] as number);
        this.groundShow.set(String(r2(ground * 0.2)));
        if (ground > 0) {
            const height = clamp(-(pose[C.y] as number) / 90, 0, 0.55);
            const spread = r4(((pose[C.k] as number) * (1 - height)) / Math.max(0.6, pose[C.sy] as number));
            this.ground.set(`translate(${r2(pose[C.x] as number)} 0) scale(${spread} 1)`);
        }
    }

    private eye(
        index: number,
        x: number,
        arc: number,
        ownSize: number,
        pose: PoseBuffer,
        lead: { x: number; y: number },
        shift: Float64Array,
    ): void {
        const eye = this.eyes[index] as { place: Cell; path: Cell; width: Cell };
        const bow = Math.min(1, Math.abs(arc));
        const flat = clamp(bow / FLATTEN);
        const curve = clamp((bow - FLATTEN) / (1 - FLATTEN));
        const size = (pose[C.size] as number) * ownSize * mix(this.features, 1 + (this.features - 1) * 0.5, flat);
        const open = Math.max(0.17, mix(pose[C.open] as number, 1, flat));
        const w = Math.max(0.01, 12.5 * flat);
        const h = 5.6 * curve * Math.sign(arc);
        eye.place.set(
            `translate(${r2(x + lead.x + (shift[index * 2] as number))} ${r2(EYE.y + lead.y + (shift[index * 2 + 1] as number))}) scale(${r4(size)} ${r4(size * open)})`,
        );
        eye.path.set(
            `M${r2(-w)} ${r2(h)}C${r2(-w * 0.62)} ${r2(-h * 1.5)} ${r2(w * 0.62)} ${r2(-h * 1.5)} ${r2(w)} ${r2(h)}`,
        );
        eye.width.set(String(r2(mix(EYE.radius * 2, 8.4, Math.sqrt(flat)))));
    }

    destroy(): void {
        for (const node of this.nodes) node.remove();
    }
}
