import { base64FromBytes, dataImageUrls, dataUrlFromBytes } from "./imageDataUrl";

function bytesOf(text: string): Uint8Array {
    return new TextEncoder().encode(text);
}

describe("image data URLs", () => {
    it("encodes bytes as standard base64 with padding", () => {
        expect(base64FromBytes(new Uint8Array(0))).toBe("");
        expect(base64FromBytes(bytesOf("f"))).toBe("Zg==");
        expect(base64FromBytes(bytesOf("fo"))).toBe("Zm8=");
        expect(base64FromBytes(bytesOf("foo"))).toBe("Zm9v");
        expect(base64FromBytes(bytesOf("foobar"))).toBe("Zm9vYmFy");
        expect(base64FromBytes(new Uint8Array([0, 255, 128, 64]))).toBe("AP+AQA==");
        const long = new Uint8Array(40000);
        for (let index = 0; index < long.length; index += 1) long[index] = index % 256;
        expect(base64FromBytes(long)).toBe(Buffer.from(long).toString("base64"));
    });

    it("builds base64 data URLs with the response media type", () => {
        expect(dataUrlFromBytes(bytesOf("image-bytes"), "image/png")).toBe(
            "data:image/png;base64,aW1hZ2UtYnl0ZXM=",
        );
        expect(dataUrlFromBytes(bytesOf("image-bytes"), "image/jpeg;charset=utf-8")).toBe(
            "data:image/jpeg;base64,aW1hZ2UtYnl0ZXM=",
        );
        expect(dataUrlFromBytes(bytesOf("image-bytes"), "")).toBe(
            "data:image/jpeg;base64,aW1hZ2UtYnl0ZXM=",
        );
    });

    it("creates data URLs through the native image factory and revokes as a no-op", () => {
        const url = dataImageUrls.create(bytesOf("image-bytes"), "image/jpeg");
        expect(url).toBe("data:image/jpeg;base64,aW1hZ2UtYnl0ZXM=");
        expect(dataImageUrls.revoke(url ?? "")).toBeUndefined();
    });
});
