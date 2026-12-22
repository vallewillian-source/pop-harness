import type { ImageUrlFactory } from "@console/platform";

const BASE64_ALPHABET = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

export function base64FromBytes(bytes: Uint8Array): string {
    const chunks: string[] = [];
    let chunk = "";
    for (let index = 0; index < bytes.length; index += 3) {
        const first = bytes[index] ?? 0;
        const hasSecond = index + 1 < bytes.length;
        const hasThird = index + 2 < bytes.length;
        const second = hasSecond ? (bytes[index + 1] ?? 0) : 0;
        const third = hasThird ? (bytes[index + 2] ?? 0) : 0;
        chunk += BASE64_ALPHABET.charAt(first >> 2);
        chunk += BASE64_ALPHABET.charAt(((first & 3) << 4) | (second >> 4));
        chunk += hasSecond
            ? BASE64_ALPHABET.charAt(((second & 15) << 2) | (third >> 6))
            : "=";
        chunk += hasThird ? BASE64_ALPHABET.charAt(third & 63) : "=";
        if (chunk.length >= 16384) {
            chunks.push(chunk);
            chunk = "";
        }
    }
    if (chunk.length > 0) chunks.push(chunk);
    return chunks.join("");
}

export function dataUrlFromBytes(bytes: Uint8Array, mimeType: string): string {
    const mediaType = mimeType.split(";")[0]?.trim().toLowerCase() ?? "";
    const type = mediaType === "" ? "image/jpeg" : mediaType;
    return `data:${type};base64,${base64FromBytes(bytes)}`;
}

export const dataImageUrls: ImageUrlFactory = {
    create: (bytes, mimeType) => dataUrlFromBytes(bytes, mimeType),
    revoke: () => undefined,
};
