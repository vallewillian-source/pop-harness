export type Point = { x: number; y: number };
export type Size = { width: number; height: number };
export type FractionRect = { x: number; y: number; w: number; h: number };
export type PixelRect = { x: number; y: number; w: number; h: number };
export type Rotation = 0 | 90 | 180 | 270;
export type ResizeHandle = "n" | "ne" | "e" | "se" | "s" | "sw" | "w" | "nw";

export type PageBox = {
  viewBox: readonly [number, number, number, number];
  rotation?: number;
  userUnit?: number;
};

export type PageLayout = {
  index: number;
  top: number;
  width: number;
  height: number;
};

export type PagesLayout = {
  pages: PageLayout[];
  contentWidth: number;
  contentHeight: number;
};

export type PageRange = {
  start: number;
  end: number;
};

export const MIN_ZOOM = 0.5;
export const MAX_ZOOM = 3;

export function clamp(value: number, minimum: number, maximum: number): number {
  return Math.min(maximum, Math.max(minimum, value));
}

export function clampZoom(zoom: number): number {
  if (!Number.isFinite(zoom)) return 1;
  return clamp(zoom, MIN_ZOOM, MAX_ZOOM);
}

export function normalizeRotation(rotation: number): Rotation {
  if (!Number.isFinite(rotation)) return 0;
  const normalized = ((Math.round(rotation / 90) * 90) % 360 + 360) % 360;
  return normalized as Rotation;
}

export function displayedPageSize(box: PageBox): Size {
  const [x1, y1, x2, y2] = box.viewBox;
  const userUnit =
    box.userUnit !== undefined && Number.isFinite(box.userUnit) && box.userUnit > 0
      ? box.userUnit
      : 1;
  const width = Math.max(0, x2 - x1) * userUnit;
  const height = Math.max(0, y2 - y1) * userUnit;
  const rotation = normalizeRotation(box.rotation ?? 0);
  if (rotation === 90 || rotation === 270) {
    return { width: height, height: width };
  }
  return { width, height };
}

export function zoomedPageSize(pageSize: Size, zoom: number): Size {
  const safeZoom = clampZoom(zoom);
  return { width: pageSize.width * safeZoom, height: pageSize.height * safeZoom };
}

export function screenToFraction(point: Point, pageSize: Size, zoom: number): Point {
  const size = zoomedPageSize(pageSize, zoom);
  return {
    x: size.width > 0 ? clamp(point.x / size.width, 0, 1) : 0,
    y: size.height > 0 ? clamp(point.y / size.height, 0, 1) : 0,
  };
}

export function fractionToScreen(point: Point, pageSize: Size, zoom: number): Point {
  const size = zoomedPageSize(pageSize, zoom);
  return { x: point.x * size.width, y: point.y * size.height };
}

export function screenDeltaToFraction(delta: Point, pageSize: Size, zoom: number): Point {
  const size = zoomedPageSize(pageSize, zoom);
  return {
    x: size.width > 0 ? delta.x / size.width : 0,
    y: size.height > 0 ? delta.y / size.height : 0,
  };
}

export function normalizeFractionRect(rect: FractionRect): FractionRect {
  const x = rect.w < 0 ? rect.x + rect.w : rect.x;
  const y = rect.h < 0 ? rect.y + rect.h : rect.y;
  return { x, y, w: Math.abs(rect.w), h: Math.abs(rect.h) };
}

export function rectScreenToFraction(rect: PixelRect, pageSize: Size, zoom: number): FractionRect {
  const start = screenToFraction({ x: rect.x, y: rect.y }, pageSize, zoom);
  const end = screenToFraction({ x: rect.x + rect.w, y: rect.y + rect.h }, pageSize, zoom);
  return normalizeFractionRect({
    x: start.x,
    y: start.y,
    w: end.x - start.x,
    h: end.y - start.y,
  });
}

export function rectFractionToScreen(
  rect: FractionRect,
  pageSize: Size,
  zoom: number,
): PixelRect {
  const normalized = normalizeFractionRect(rect);
  const size = zoomedPageSize(pageSize, zoom);
  return {
    x: normalized.x * size.width,
    y: normalized.y * size.height,
    w: normalized.w * size.width,
    h: normalized.h * size.height,
  };
}

export function minFractionSize(minimum: Size, pageSize: Size): Size {
  const width = pageSize.width > 0 ? Math.min(1, Math.max(0, minimum.width / pageSize.width)) : 0;
  const height =
    pageSize.height > 0 ? Math.min(1, Math.max(0, minimum.height / pageSize.height)) : 0;
  return { width, height };
}

export function clampFractionRect(rect: FractionRect, minimum: Size, pageSize: Size): FractionRect {
  const normalized = normalizeFractionRect(rect);
  const minimumFraction = minFractionSize(minimum, pageSize);
  const w = clamp(normalized.w, minimumFraction.width, 1);
  const h = clamp(normalized.h, minimumFraction.height, 1);
  const x = clamp(normalized.x, 0, 1 - w);
  const y = clamp(normalized.y, 0, 1 - h);
  return { x, y, w, h };
}

export function resizeFractionRect(
  rect: FractionRect,
  handle: ResizeHandle,
  pointer: Point,
  minimum: Size,
  pageSize: Size,
): FractionRect {
  const normalized = normalizeFractionRect(rect);
  const minimumFraction = minFractionSize(minimum, pageSize);
  const px = clamp(pointer.x, 0, 1);
  const py = clamp(pointer.y, 0, 1);
  const left = normalized.x;
  const top = normalized.y;
  const right = normalized.x + normalized.w;
  const bottom = normalized.y + normalized.h;
  const movesWest = handle === "w" || handle === "nw" || handle === "sw";
  const movesEast = handle === "e" || handle === "ne" || handle === "se";
  const movesNorth = handle === "n" || handle === "nw" || handle === "ne";
  const movesSouth = handle === "s" || handle === "sw" || handle === "se";
  let newLeft = left;
  let newRight = right;
  let newTop = top;
  let newBottom = bottom;
  if (movesWest) {
    newLeft = clamp(px, 0, Math.max(0, right - minimumFraction.width));
  }
  if (movesEast) {
    newRight = clamp(px, Math.min(1, left + minimumFraction.width), 1);
  }
  if (movesNorth) {
    newTop = clamp(py, 0, Math.max(0, bottom - minimumFraction.height));
  }
  if (movesSouth) {
    newBottom = clamp(py, Math.min(1, top + minimumFraction.height), 1);
  }
  return {
    x: newLeft,
    y: newTop,
    w: Math.max(minimumFraction.width, newRight - newLeft),
    h: Math.max(minimumFraction.height, newBottom - newTop),
  };
}

export function layoutPages(
  pageSizes: readonly Size[],
  zoom: number,
  gap = 16,
  padding = 16,
): PagesLayout {
  const safeZoom = clampZoom(zoom);
  const pages: PageLayout[] = [];
  let top = padding;
  let widest = 0;
  for (let index = 0; index < pageSizes.length; index += 1) {
    const page = pageSizes[index];
    if (page === undefined) continue;
    const width = page.width * safeZoom;
    const height = page.height * safeZoom;
    pages.push({ index, top, width, height });
    widest = Math.max(widest, width);
    top += height + gap;
  }
  const contentHeight = pages.length === 0 ? padding * 2 : top - gap + padding;
  return { pages, contentWidth: widest + padding * 2, contentHeight };
}

export function visiblePageRange(
  pageSizes: readonly Size[],
  zoom: number,
  scrollTop: number,
  viewportHeight: number,
  overscan = 600,
  gap = 16,
  padding = 16,
): PageRange {
  const layout = layoutPages(pageSizes, zoom, gap, padding);
  if (layout.pages.length === 0) return { start: 0, end: -1 };
  const top = scrollTop - Math.max(0, overscan);
  const bottom = scrollTop + Math.max(0, viewportHeight) + Math.max(0, overscan);
  let start = -1;
  let end = -1;
  for (const page of layout.pages) {
    const pageBottom = page.top + page.height;
    if (pageBottom >= top && page.top <= bottom) {
      if (start === -1) start = page.index;
      end = page.index;
    }
  }
  if (start === -1) {
    let bestIndex = layout.pages[0]?.index ?? 0;
    let bestDistance = Number.POSITIVE_INFINITY;
    for (const page of layout.pages) {
      const distance = Math.abs(page.top - scrollTop);
      if (distance < bestDistance) {
        bestDistance = distance;
        bestIndex = page.index;
      }
    }
    return { start: bestIndex, end: bestIndex };
  }
  return { start, end };
}

export function activePageIndex(
  pageSizes: readonly Size[],
  zoom: number,
  scrollTop: number,
  viewportHeight: number,
  gap = 16,
  padding = 16,
): number {
  const layout = layoutPages(pageSizes, zoom, gap, padding);
  const first = layout.pages[0];
  if (first === undefined) return 0;
  const center = scrollTop + Math.max(0, viewportHeight) / 2;
  let best = first;
  let bestDistance = Number.POSITIVE_INFINITY;
  for (const page of layout.pages) {
    const pageCenter = page.top + page.height / 2;
    const distance = Math.abs(pageCenter - center);
    if (distance < bestDistance) {
      bestDistance = distance;
      best = page;
    }
  }
  return best.index;
}
