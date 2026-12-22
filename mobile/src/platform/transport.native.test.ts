jest.mock("expo/fetch", () => ({ fetch: jest.fn() }));
jest.mock("@react-native-async-storage/async-storage", () =>
    jest.requireActual("@react-native-async-storage/async-storage/jest/async-storage-mock"),
);

import { dataImageUrls } from "./imageDataUrl";
import { mobilePlatform } from "./transport.native";

describe("native mobile platform image URLs", () => {
    it("returns base64 data URLs instead of creating browser object URLs", () => {
        expect(mobilePlatform.imageUrls).toBe(dataImageUrls);
        const url = mobilePlatform.imageUrls.create(new Uint8Array([1, 2, 3]), "image/jpeg");
        expect(url).toBe("data:image/jpeg;base64,AQID");
        expect(() => mobilePlatform.imageUrls.revoke(url ?? "")).not.toThrow();
    });
});
