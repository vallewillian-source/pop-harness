export const MAX_AVATAR_INPUT_BYTES = 5 * 1024 * 1024;
export const MAX_AVATAR_OUTPUT_DIMENSION = 512;
export const AVATAR_IMAGE_ACCEPT = "image/png,image/jpeg,image/webp";
export const AVATAR_IMAGE_MIME_TYPES = ["image/png", "image/jpeg", "image/webp"] as const;

export type AvatarImageProblem = "empty" | "type" | "size";

export type AvatarImageValidation =
    | { ok: true }
    | { ok: false; problem: AvatarImageProblem };

export type PreparedAvatarImage = {
    blob: Blob;
    name: string;
    type: string;
    size: number;
    previewUrl: string;
};

export class AvatarImageError extends Error {
    readonly problem: AvatarImageProblem;

    constructor(problem: AvatarImageProblem) {
        super(problem);
        this.name = "AvatarImageError";
        this.problem = problem;
    }
}

const MIME_BY_EXTENSION: Record<string, string> = {
    png: "image/png",
    jpg: "image/jpeg",
    jpeg: "image/jpeg",
    webp: "image/webp",
};

export function validateAvatarImageFile(file: File): AvatarImageValidation {
    if (file.size === 0) return { ok: false, problem: "empty" };
    const mime = file.type.trim().toLowerCase();
    if ((AVATAR_IMAGE_MIME_TYPES as readonly string[]).includes(mime)) {
        return file.size > MAX_AVATAR_INPUT_BYTES
            ? { ok: false, problem: "size" }
            : { ok: true };
    }
    const dot = file.name.lastIndexOf(".");
    const extension = dot === -1 ? "" : file.name.slice(dot + 1).trim().toLowerCase();
    if (MIME_BY_EXTENSION[extension] === undefined) {
        return { ok: false, problem: "type" };
    }
    return file.size > MAX_AVATAR_INPUT_BYTES
        ? { ok: false, problem: "size" }
        : { ok: true };
}

export function centerSquareCrop(
    width: number,
    height: number,
): { x: number; y: number; size: number } {
    const size = Math.max(1, Math.min(Math.trunc(width), Math.trunc(height)));
    return {
        x: Math.floor((Math.trunc(width) - size) / 2),
        y: Math.floor((Math.trunc(height) - size) / 2),
        size,
    };
}

export function avatarOutputDimension(width: number, height: number): number {
    return Math.min(centerSquareCrop(width, height).size, MAX_AVATAR_OUTPUT_DIMENSION);
}

function createPreviewUrl(blob: Blob): string {
    try {
        return URL.createObjectURL(blob);
    } catch {
        return "";
    }
}

function fallbackPrepared(file: File): PreparedAvatarImage {
    return {
        blob: file,
        name: file.name,
        type: file.type,
        size: file.size,
        previewUrl: createPreviewUrl(file),
    };
}

function loadImageElement(file: File): Promise<HTMLImageElement | null> {
    return new Promise((resolve) => {
        let objectUrl = "";
        try {
            objectUrl = URL.createObjectURL(file);
        } catch {
            resolve(null);
            return;
        }
        const image = new Image();
        const finish = (value: HTMLImageElement | null) => {
            try {
                URL.revokeObjectURL(objectUrl);
            } catch {
                return;
            }
            resolve(value);
        };
        image.onload = () => finish(image);
        image.onerror = () => finish(null);
        image.src = objectUrl;
    });
}

function canvasBlob(canvas: HTMLCanvasElement, type: string): Promise<Blob | null> {
    return new Promise((resolve) => {
        canvas.toBlob((blob) => resolve(blob), type, 0.9);
    });
}

async function rasterize(file: File): Promise<Blob | null> {
    try {
        if (typeof document === "undefined") return null;
        const canvas = document.createElement("canvas");
        const context = canvas.getContext("2d");
        if (context === null) return null;
        let source: ImageBitmap | HTMLImageElement;
        let width = 0;
        let height = 0;
        if (typeof createImageBitmap === "function") {
            const bitmap = await createImageBitmap(file);
            source = bitmap;
            width = bitmap.width;
            height = bitmap.height;
        } else {
            const image = await loadImageElement(file);
            if (image === null) return null;
            source = image;
            width = image.naturalWidth;
            height = image.naturalHeight;
        }
        if (width <= 0 || height <= 0) return null;
        const crop = centerSquareCrop(width, height);
        const output = avatarOutputDimension(width, height);
        canvas.width = output;
        canvas.height = output;
        context.drawImage(
            source,
            crop.x,
            crop.y,
            crop.size,
            crop.size,
            0,
            0,
            output,
            output,
        );
        const webp = await canvasBlob(canvas, "image/webp");
        if (webp !== null && webp.size > 0) return webp;
        const png = await canvasBlob(canvas, "image/png");
        return png !== null && png.size > 0 ? png : null;
    } catch {
        return null;
    }
}

export async function prepareAvatarImage(file: File): Promise<PreparedAvatarImage> {
    const validation = validateAvatarImageFile(file);
    if (!validation.ok) throw new AvatarImageError(validation.problem);
    const raster = await rasterize(file);
    if (raster === null) return fallbackPrepared(file);
    const type = raster.type === "" ? file.type : raster.type;
    const name =
        type === "image/png"
            ? "avatar.png"
            : type === "image/webp"
              ? "avatar.webp"
              : "avatar.jpg";
    return {
        blob: raster,
        name,
        type,
        size: raster.size,
        previewUrl: createPreviewUrl(raster),
    };
}
