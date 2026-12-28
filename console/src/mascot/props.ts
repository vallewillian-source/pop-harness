export type PropLayer = "back" | "front";

export type Box = readonly [left: number, top: number, right: number, bottom: number];

export type PropShape = {
    layer: PropLayer;
    box: Box | ((level: number) => Box);
    draw: (detailed: boolean) => string;
    under?: (detailed: boolean) => string;
    level?: (node: SVGGElement, value: number) => void;
    leave?: "toss" | "fade";
    lens?: { radius: number; zoom: number; compact: number };
};

const shapes = new Map<string, PropShape>();

export function registerProp(kind: string, shape: PropShape): void {
    if (shapes.has(kind)) throw new Error(`mascot: prop "${kind}" is registered twice`);
    shapes.set(kind, shape);
}

export function propShape(kind: string): PropShape {
    const shape = shapes.get(kind);
    if (shape === undefined) throw new Error(`mascot: prop "${kind}" is not registered`);
    return shape;
}

export function propBox(shape: PropShape, level: number): Box {
    return typeof shape.box === "function" ? shape.box(level) : shape.box;
}

export function propKinds(): string[] {
    return [...shapes.keys()];
}

export function hasProp(kind: string): boolean {
    return shapes.has(kind);
}
