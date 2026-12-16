import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
    AvatarImageError,
    MAX_AVATAR_INPUT_BYTES,
    avatarOutputDimension,
    centerSquareCrop,
    prepareAvatarImage,
    validateAvatarImageFile,
} from "./imagePrepare";

const createObjectURL = vi.fn();

function imageFile(name: string, type: string, bytes = 128): File {
    return new File([new Uint8Array(bytes)], name, { type });
}

beforeEach(() => {
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => "blob:prepared-1");
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("validateAvatarImageFile", () => {
    it("accepts png, jpeg and webp by mime type", () => {
        expect(validateAvatarImageFile(imageFile("a.png", "image/png"))).toEqual({ ok: true });
        expect(validateAvatarImageFile(imageFile("a.jpg", "image/jpeg"))).toEqual({ ok: true });
        expect(validateAvatarImageFile(imageFile("a.webp", "image/webp"))).toEqual({ ok: true });
    });

    it("accepts a known extension when the mime type is missing", () => {
        expect(validateAvatarImageFile(imageFile("photo.JPG", ""))).toEqual({ ok: true });
        expect(validateAvatarImageFile(imageFile("photo.webp", "application/octet-stream"))).toEqual({
            ok: true,
        });
    });

    it("rejects empty, unsupported and oversized files", () => {
        expect(validateAvatarImageFile(imageFile("a.png", "image/png", 0))).toEqual({
            ok: false,
            problem: "empty",
        });
        expect(validateAvatarImageFile(imageFile("a.gif", "image/gif"))).toEqual({
            ok: false,
            problem: "type",
        });
        expect(validateAvatarImageFile(imageFile("a.svg", "image/svg+xml"))).toEqual({
            ok: false,
            problem: "type",
        });
        expect(validateAvatarImageFile(imageFile("no-extension", ""))).toEqual({
            ok: false,
            problem: "type",
        });
        const oversized = new File([new Uint8Array(MAX_AVATAR_INPUT_BYTES + 1)], "big.png", {
            type: "image/png",
        });
        expect(validateAvatarImageFile(oversized)).toEqual({ ok: false, problem: "size" });
    });
});

describe("prepareAvatarImage", () => {
    it("falls back to the validated file when canvas is unavailable", async () => {
        const file = imageFile("photo.png", "image/png", 2048);
        const prepared = await prepareAvatarImage(file);

        expect(prepared.blob).toBe(file);
        expect(prepared.name).toBe("photo.png");
        expect(prepared.type).toBe("image/png");
        expect(prepared.size).toBe(2048);
        expect(prepared.previewUrl).toBe("blob:prepared-1");
        expect(createObjectURL).toHaveBeenCalledWith(file);
    });

    it("rejects an unsupported file with the typed problem", async () => {
        await expect(prepareAvatarImage(imageFile("a.gif", "image/gif"))).rejects.toBeInstanceOf(
            AvatarImageError,
        );
        await expect(prepareAvatarImage(imageFile("a.gif", "image/gif"))).rejects.toMatchObject({
            problem: "type",
        });
        await expect(
            prepareAvatarImage(imageFile("a.png", "image/png", 0)),
        ).rejects.toMatchObject({ problem: "empty" });
    });
});

describe("square crop geometry", () => {
    it("centers the crop on the shorter side", () => {
        expect(centerSquareCrop(800, 400)).toEqual({ x: 200, y: 0, size: 400 });
        expect(centerSquareCrop(400, 900)).toEqual({ x: 0, y: 250, size: 400 });
        expect(centerSquareCrop(401, 401)).toEqual({ x: 0, y: 0, size: 401 });
        expect(centerSquareCrop(1, 1)).toEqual({ x: 0, y: 0, size: 1 });
    });

    it("caps the output dimension at 512 without upscaling small images", () => {
        expect(avatarOutputDimension(2000, 1000)).toBe(512);
        expect(avatarOutputDimension(300, 900)).toBe(300);
        expect(avatarOutputDimension(2048, 2048)).toBe(512);
    });
});
