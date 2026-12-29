import { frameFor, viewBoxFor } from "./figure";
import type { Box } from "./props";

const NS = "http://www.w3.org/2000/svg";
const LOOKS = ["fill", "stroke", "stroke-width", "stroke-linecap", "stroke-linejoin", "fill-opacity"] as const;
const FACTS = [...LOOKS, "d", "transform", "opacity", "visibility", "display", "class", "stroke-dasharray", "stroke-dashoffset", "x", "y", "width", "height", "rx", "ry", "cx", "cy", "r"] as const;
const OUTLINES = new Set(["d", "x", "y", "width", "height", "rx", "ry", "cx", "cy", "r"]);
const MARGIN = 2;

type Look = Partial<Record<(typeof LOOKS)[number], string>>;
type Fact = (typeof FACTS)[number];
type Matrix = readonly [number, number, number, number, number, number];
type Ink = {
    fill: string;
    stroke: string;
    width: number;
    cap: string;
    join: string;
    fillAlpha: number;
    hidden: boolean;
};

const DEFAULT_INK: Ink = { fill: "#000", stroke: "none", width: 1, cap: "butt", join: "miter", fillAlpha: 1, hidden: false };

function multiply(a: Matrix, b: Matrix): Matrix {
    return [
        a[0] * b[0] + a[2] * b[1],
        a[1] * b[0] + a[3] * b[1],
        a[0] * b[2] + a[2] * b[3],
        a[1] * b[2] + a[3] * b[3],
        a[0] * b[4] + a[2] * b[5] + a[4],
        a[1] * b[4] + a[3] * b[5] + a[5],
    ];
}

export function parseTransform(text: string): Matrix {
    let matrix: Matrix = [1, 0, 0, 1, 0, 0];
    for (const [, name, inside] of text.matchAll(/([a-z]+)\(([^)]*)\)/gi)) {
        const n = (inside as string).trim().split(/[\s,]+/).map(Number);
        const at = (index: number, fallback = 0) => n[index] ?? fallback;
        if (name === "matrix") matrix = multiply(matrix, [at(0), at(1), at(2), at(3), at(4), at(5)]);
        if (name === "translate") matrix = multiply(matrix, [1, 0, 0, 1, at(0), at(1)]);
        if (name === "scale") matrix = multiply(matrix, [at(0), 0, 0, at(1, at(0)), 0, 0]);
        if (name === "rotate") {
            const angle = (at(0) * Math.PI) / 180;
            const [cos, sin] = [Math.cos(angle), Math.sin(angle)];
            const [x, y] = [at(1), at(2)];
            matrix = multiply(matrix, [cos, sin, -sin, cos, x - cos * x + sin * y, y - sin * x - cos * y]);
        }
    }
    return matrix;
}

class Mark {
    readonly children: Mark[];
    readonly facts: Partial<Record<Fact, string>> = {};
    matrix: Matrix | null = null;
    path: Path2D | null = null;
    dash: number[] = [];
    dashShift = 0;
    looks: Look = {};
    private readonly leaf: boolean;
    private readonly changing: boolean;
    private readonly inline: string;
    private stale = true;

    constructor(
        readonly node: Element,
        root: boolean,
        lively: boolean,
    ) {
        this.leaf = !["g", "svg", "defs"].includes(node.tagName);
        this.changing = root || lively || node.hasAttribute("data-part");
        this.inline = (node as SVGElement).style?.stroke ?? "";
        this.children = this.leaf ? [] : [...node.children].map((child) => new Mark(child, false, lively));
    }

    refresh(looks: (names: string) => Look): void {
        if (!this.stale && !this.changing) return;
        this.stale = false;
        let outline = this.path === null;
        for (const name of FACTS) {
            const value = this.node.getAttribute(name) ?? undefined;
            if (value === this.facts[name]) continue;
            this.facts[name] = value;
            if (OUTLINES.has(name)) outline = true;
            if (name === "transform") this.matrix = value === undefined ? null : parseTransform(value);
            if (name === "class") this.looks = value === undefined ? {} : looks(value);
            if (name === "stroke-dashoffset") this.dashShift = Number(value ?? 0);
            if (name === "stroke-dasharray") this.dash = value === undefined ? [] : value.trim().split(/[\s,]+/).map(Number);
        }
        if (this.leaf && outline) this.path = this.trace();
    }

    forget(): void {
        this.stale = true;
        delete this.facts.class;
        for (const child of this.children) child.forget();
    }

    ink(from: Ink): Ink {
        const pick = (name: (typeof LOOKS)[number]) => this.looks[name] ?? this.facts[name];
        const alpha = pick("fill-opacity");
        const width = pick("stroke-width");
        const seen = this.facts.visibility;
        return {
            fill: pick("fill") ?? from.fill,
            stroke: this.inline !== "" ? this.inline : (pick("stroke") ?? from.stroke),
            width: width === undefined ? from.width : Number.parseFloat(width),
            cap: pick("stroke-linecap") ?? from.cap,
            join: pick("stroke-linejoin") ?? from.join,
            fillAlpha: alpha === undefined ? from.fillAlpha : Number(alpha),
            hidden: seen === undefined ? from.hidden : seen === "hidden",
        };
    }

    private trace(): Path2D {
        const { facts } = this;
        const n = (name: Fact) => Number.parseFloat(facts[name] ?? "0");
        if (this.node.tagName === "path") return new Path2D(facts.d ?? "");
        const path = new Path2D();
        if (this.node.tagName === "circle") path.arc(n("cx"), n("cy"), n("r"), 0, Math.PI * 2);
        if (this.node.tagName === "ellipse") path.ellipse(n("cx"), n("cy"), n("rx"), n("ry"), 0, 0, Math.PI * 2);
        if (this.node.tagName === "rect") {
            const [width, height] = [n("width"), n("height")];
            const rx = facts.rx === undefined ? n("ry") : n("rx");
            const ry = facts.ry === undefined ? rx : n("ry");
            if (width > 0 && height > 0) {
                path.roundRect(n("x"), n("y"), width, height, { x: Math.min(rx, width / 2), y: Math.min(ry, height / 2) });
            }
        }
        return path;
    }
}

export class Painter {
    private readonly context: CanvasRenderingContext2D | null;
    private readonly frame: Box;
    private readonly unit: number;
    private readonly offset: { x: number; y: number };
    private readonly extent: { width: number; height: number };
    private readonly marks = new WeakMap<Element, Mark>();
    private readonly paints = new Map<string, string | CanvasGradient>();
    private readonly looks = new Map<string, Look>();
    private readonly watcher: MutationObserver | null = null;
    private scratch: CanvasRenderingContext2D | null = null;
    private ratio = 0;
    private known: Mark[] = [];

    constructor(
        private readonly canvas: HTMLCanvasElement,
        private readonly root: SVGSVGElement,
        size: number,
        restyled: () => void = () => undefined,
    ) {
        const [viewLeft, viewTop, side] = viewBoxFor(size).split(" ").map(Number) as [number, number, number];
        const unit = size / side;
        const [left, top, right, bottom] = frameFor(size);
        this.unit = unit;
        this.offset = {
            x: Math.ceil((viewLeft - left) * unit) + MARGIN,
            y: Math.ceil((viewTop - top) * unit) + MARGIN,
        };
        this.extent = {
            width: this.offset.x + Math.ceil((right - viewLeft) * unit) + MARGIN,
            height: this.offset.y + Math.ceil((bottom - viewTop) * unit) + MARGIN,
        };
        this.frame = [viewLeft - this.offset.x / unit, viewTop - this.offset.y / unit, right, bottom];
        const { style } = canvas;
        style.left = `${-this.offset.x}px`;
        style.top = `${-this.offset.y}px`;
        style.width = `${this.extent.width}px`;
        style.height = `${this.extent.height}px`;
        this.context = typeof CanvasRenderingContext2D === "undefined" ? null : canvas.getContext("2d");
        if (this.context === null) return;
        this.watcher = new MutationObserver(() => {
            this.looks.clear();
            this.paints.clear();
            for (const mark of this.known) mark.forget();
            restyled();
        });
        this.watcher.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme", "class"] });
    }

    paint(): void {
        const context = this.context;
        if (context === null) return;
        const ratio = window.devicePixelRatio || 1;
        if (ratio !== this.ratio) {
            this.ratio = ratio;
            this.canvas.width = Math.round(this.extent.width * ratio);
            this.canvas.height = Math.round(this.extent.height * ratio);
            this.scratch = null;
            this.paints.clear();
        }
        this.learn();
        context.setTransform(1, 0, 0, 1, 0, 0);
        context.clearRect(0, 0, this.canvas.width, this.canvas.height);
        this.home(context);
        for (const mark of this.known) this.draw(context, mark, DEFAULT_INK, 1);
    }

    destroy(): void {
        this.watcher?.disconnect();
    }

    private home(context: CanvasRenderingContext2D): void {
        const scale = this.unit * this.ratio;
        context.setTransform(scale, 0, 0, scale, -this.frame[0] * scale, -this.frame[1] * scale);
    }

    private learn(): void {
        const fresh: Element[] = [];
        const list: Mark[] = [];
        const add = (node: Element, lively: boolean) => {
            let mark = this.marks.get(node);
            if (mark === undefined) {
                mark = new Mark(node, true, lively);
                this.marks.set(node, mark);
                fresh.push(node);
            }
            list.push(mark);
        };
        for (const layer of this.root.children) {
            if (layer.tagName === "defs") continue;
            if (layer.hasAttribute("data-layer")) for (const prop of layer.children) add(prop, false);
            else add(layer, true);
        }
        this.known = list;
        const names = new Set<string>();
        for (const node of fresh) {
            if (node.hasAttribute("class")) names.add(node.getAttribute("class") as string);
            for (const inner of node.querySelectorAll("[class]")) names.add(inner.getAttribute("class") as string);
        }
        this.study([...names].filter((name) => !this.looks.has(name)));
    }

    private study(names: readonly string[]): void {
        if (names.length === 0) return;
        const svg = document.createElementNS(NS, "svg");
        svg.setAttribute("style", "position:absolute;width:0;height:0;visibility:hidden");
        const probes = ["", ...names].map((name) => {
            const probe = document.createElementNS(NS, "path");
            if (name !== "") probe.setAttribute("class", name);
            svg.appendChild(probe);
            return probe;
        });
        (this.canvas.parentElement ?? document.body).appendChild(svg);
        const read = (probe: Element) => {
            const style = getComputedStyle(probe);
            return LOOKS.map((look) => style.getPropertyValue(look));
        };
        const plain = read(probes[0] as Element);
        names.forEach((name, index) => {
            const values = read(probes[index + 1] as Element);
            const look: Look = {};
            LOOKS.forEach((key, slot) => {
                if (values[slot] !== plain[slot]) look[key] = values[slot];
            });
            this.looks.set(name, look);
        });
        svg.remove();
    }

    private readonly lookOf = (name: string): Look => {
        if (!this.looks.has(name)) this.study([name]);
        return this.looks.get(name) ?? {};
    };

    private draw(context: CanvasRenderingContext2D, mark: Mark, from: Ink, alpha: number): void {
        mark.refresh(this.lookOf);
        const { facts, matrix, path } = mark;
        if (facts.display === "none") return;
        const own = facts.opacity === undefined ? 1 : Number(facts.opacity);
        if (own <= 0.004) return;
        const ink = mark.ink(from);
        if (path === null && own < 0.995 && mark.children.length > 1) {
            this.fade(context, mark, ink, alpha * own);
            return;
        }
        context.save();
        if (matrix !== null) context.transform(...matrix);
        if (path === null) for (const child of mark.children) this.draw(context, child, ink, alpha * own);
        else if (!ink.hidden) this.fill(context, mark, path, ink, alpha * own);
        context.restore();
    }

    private fill(context: CanvasRenderingContext2D, mark: Mark, path: Path2D, ink: Ink, alpha: number): void {
        if (ink.fill !== "none") {
            context.globalAlpha = alpha * ink.fillAlpha;
            context.fillStyle = this.paintOf(context, ink.fill);
            context.fill(path);
        }
        if (ink.stroke === "none" || ink.width <= 0) return;
        context.globalAlpha = alpha;
        context.strokeStyle = this.paintOf(context, ink.stroke);
        context.lineWidth = ink.width;
        context.lineCap = ink.cap as CanvasLineCap;
        context.lineJoin = ink.join as CanvasLineJoin;
        context.setLineDash(mark.dash);
        context.lineDashOffset = mark.dashShift;
        context.stroke(path);
    }

    private fade(context: CanvasRenderingContext2D, mark: Mark, ink: Ink, alpha: number): void {
        if (this.scratch === null) {
            const sheet = document.createElement("canvas");
            sheet.width = this.canvas.width;
            sheet.height = this.canvas.height;
            this.scratch = sheet.getContext("2d");
        }
        const scratch = this.scratch;
        if (scratch === null) return;
        const { a, b, c, d, e, f } = context.getTransform();
        scratch.setTransform(1, 0, 0, 1, 0, 0);
        scratch.clearRect(0, 0, scratch.canvas.width, scratch.canvas.height);
        scratch.setTransform(a, b, c, d, e, f);
        if (mark.matrix !== null) scratch.transform(...mark.matrix);
        for (const child of mark.children) this.draw(scratch, child, ink, 1);
        context.save();
        context.setTransform(1, 0, 0, 1, 0, 0);
        context.globalAlpha = alpha;
        context.drawImage(scratch.canvas, 0, 0);
        context.restore();
    }

    private paintOf(context: CanvasRenderingContext2D, value: string): string | CanvasGradient {
        const known = this.paints.get(value);
        if (known !== undefined) return known;
        if (value.startsWith("var(")) {
            const color = getComputedStyle(this.canvas).getPropertyValue(value.slice(4, -1)).trim();
            this.paints.set(value, color);
            return color;
        }
        if (!value.startsWith("url(")) return value;
        const id = value.replace(/^url\(["']?#?|["']?\)$/g, "");
        const source = [...this.root.querySelectorAll("linearGradient")].find((node) => node.id === id);
        if (source === undefined) return "none";
        const at = (name: string) => Number(source.getAttribute(name) ?? 0);
        const gradient = context.createLinearGradient(at("x1"), at("y1"), at("x2"), at("y2"));
        for (const stop of source.children) {
            gradient.addColorStop(Number(stop.getAttribute("offset")), stop.getAttribute("stop-color") ?? "#000");
        }
        this.paints.set(value, gradient);
        return gradient;
    }
}

export function createSheet(): SVGSVGElement {
    return document.createElementNS(NS, "svg");
}
