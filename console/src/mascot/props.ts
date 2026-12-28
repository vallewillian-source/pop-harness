export type PropLayer = "back" | "front";

export type PropShape = {
    layer: PropLayer;
    draw: (detailed: boolean) => string;
    under?: (detailed: boolean) => string;
    level?: (node: SVGGElement, value: number) => void;
    leave?: "toss" | "fade";
    lens?: { radius: number; zoom: number };
};

const shapes = new Map<string, PropShape>();

export function registerProp(kind: string, shape: PropShape): void {
    shapes.set(kind, shape);
}

export function propShape(kind: string): PropShape {
    const shape = shapes.get(kind);
    if (shape === undefined) throw new Error(`mascot: prop "${kind}" is not registered`);
    return shape;
}

export function hasProp(kind: string): boolean {
    return shapes.has(kind);
}
