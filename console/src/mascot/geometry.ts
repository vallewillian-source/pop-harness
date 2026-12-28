export const BODY = { left: -103, right: 104, top: -80, base: 80 } as const;

export const EYE = { spread: 34, y: -14, radius: 9.5 } as const;

export const INK = "#16120a";
export const AMBER_TOP = "#f9b434";
export const AMBER_BASE = "#f5a623";

type Point = readonly [number, number];

const TAIL_START: Point = [40.4, 75.3];

const TAIL: readonly Point[] = [
    [41.3, 75.9], [42.3, 76.4], [43.2, 77],
    [46.3, 79], [49.1, 81.3], [52.3, 83.2],
    [57.9, 86.6], [66.2, 89.9], [72.5, 91.7],
    [76.6, 92.8], [88.8, 95.1], [91.1, 90.3],
    [91.6, 89.2], [91.6, 88.3], [91.3, 87.2],
    [90.7, 85.5], [88.2, 83.6], [86.8, 82.4],
    [81.5, 77.8], [75.6, 70.4], [75.1, 63.1],
    [75, 61.9], [75.2, 60.8], [75.2, 59.8],
];

const SHELL =
    "C77.8 57.5 80.8 55 83.2 52.5C93.7 41.3 101.9 25.3 103.3 9.9C103.7 5.8 103.5 1 103.4 -3.2C103.2 -15 98.8 -25.8 92.7 -35.8C91.6 -37.7 90.5 -39.6 89.2 -41.3C87.3 -43.9 84.8 -46.3 82.5 -48.5C76.2 -54.9 70.4 -59.1 62.7 -63.8C60.6 -65.1 58.4 -66.5 56.2 -67.6C54 -68.8 51.6 -69.7 49.3 -70.7C45.9 -72 42.5 -73.4 39.1 -74.4C23.4 -79.3 3.7 -81.1 -12.7 -79.6C-19 -79 -25.7 -77.4 -31.9 -76C-35.1 -75.3 -38.3 -74.7 -41.4 -73.7C-54.9 -69.7 -67.6 -62.3 -78.2 -53.2C-81.2 -50.7 -84.2 -47.9 -86.8 -44.8C-90.7 -40.2 -93.8 -34.6 -96.5 -29.2C-100.1 -22 -101.5 -16.3 -102.7 -8.5C-103 -6.4 -103.4 -4.1 -103.4 -2C-103.8 6.7 -101.6 18.8 -98.2 26.8C-94.2 36.2 -88.7 44.6 -81.5 51.9C-76.6 56.8 -69.2 62.3 -63.2 65.6C-59.8 67.5 -56 69 -52.4 70.6C-49.4 72 -46.5 73.5 -43.5 74.5C-40.1 75.7 -36.4 76.5 -32.9 77.2C-21.4 79.8 -9.1 81.5 2.7 81C10 80.7 18.4 79.9 25.5 78.4C29.4 77.7 33.3 76.3 37.1 75.7C38.2 75.5 39.3 75.5 40.4 75.3Z";

const PIVOT: Point = [57, 64];
const AXIS: Point = [0.82, 0.57];
const REACH = 42;

const WEIGHTS = TAIL.map(([x, y]) => {
    const along = ((x - PIVOT[0]) * AXIS[0] + (y - PIVOT[1]) * AXIS[1]) / REACH;
    const u = Math.min(1, Math.max(0, along));
    return u * u * (3 - 2 * u);
});

const round = (value: number) => Math.round(value * 100) / 100;

export function bodyPath(bend: number): string {
    let path = `M${TAIL_START[0]} ${TAIL_START[1]}`;
    for (let index = 0; index < TAIL.length; index += 1) {
        const [x, y] = TAIL[index] as Point;
        const angle = (bend * (WEIGHTS[index] as number) * Math.PI) / 180;
        const cos = Math.cos(angle);
        const sin = Math.sin(angle);
        const dx = x - PIVOT[0];
        const dy = y - PIVOT[1];
        path += `${index % 3 === 0 ? "C" : " "}${round(PIVOT[0] + dx * cos - dy * sin)} ${round(PIVOT[1] + dx * sin + dy * cos)}`;
    }
    return path + SHELL;
}

export const REST_BODY = bodyPath(0);

export type Features = { eye: number; eyeY: number; mouth: string; stroke: number };

const REGULAR: Features = {
    eye: 9.5,
    eyeY: -14,
    mouth: "M-30 16C-18 40 18 40 30 16C18 40 -18 40 -30 16Z",
    stroke: 10,
};

const SMALL: Features = {
    eye: 12.5,
    eyeY: -15,
    mouth: "M-31 15C-19 41 19 41 31 15C19 41 -19 41 -31 15Z",
    stroke: 13.5,
};

const TINY: Features = {
    eye: 15.5,
    eyeY: -16,
    mouth: "M-32 15C-20 43 20 43 32 15C20 43 -20 43 -32 15Z",
    stroke: 17,
};

export const ICON_VIEW_BOX = "-105.5 -99.5 212 212";

export function iconFeatures(size: number): Features {
    if (size <= 20) return TINY;
    return size <= 28 ? SMALL : REGULAR;
}
