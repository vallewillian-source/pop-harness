jest.mock("@console/platform", () =>
    jest.requireActual("./testPlatform").createMockPlatformModule(),
);
jest.mock("@react-native-async-storage/async-storage", () =>
    jest.requireActual("@react-native-async-storage/async-storage/jest/async-storage-mock"),
);

import { configurePlatform, platform } from "@console/platform";
import { initPlatform } from "../core/init";

const defaults = platform();

afterEach(() => {
    configurePlatform(defaults);
});

async function readStreamedBody(response: Response): Promise<string> {
    expect(response.body).not.toBeNull();
    const reader = response.body!.getReader();
    const decoder = new TextDecoder();
    let text = "";
    for (;;) {
        const { done, value } = await reader.read();
        if (done) break;
        text += decoder.decode(value, { stream: true });
    }
    text += decoder.decode();
    return text;
}

describe("platform stream fetch", () => {
    it("reads a fake streamed body through the console platform streamFetch", async () => {
        const streamFetch = jest.fn(async () => {
            const encoder = new TextEncoder();
            const body = new ReadableStream<Uint8Array>({
                start(controller) {
                    controller.enqueue(encoder.encode("data: hello\n"));
                    controller.enqueue(encoder.encode("data: world\n"));
                    controller.close();
                },
            });
            return new Response(body, { status: 200 });
        });
        configurePlatform({ streamFetch: streamFetch as unknown as typeof fetch });
        const response = await platform().streamFetch("/events", { method: "POST" });
        expect(streamFetch).toHaveBeenCalledWith("/events", { method: "POST" });
        await expect(readStreamedBody(response)).resolves.toBe("data: hello\ndata: world\n");
    });

    it("initializes the console platform once with the mobile web defaults", () => {
        initPlatform();
        initPlatform();
        expect(platform().apiBase).toBe("");
        expect(platform().storage).toBeTruthy();
        expect(platform().sessionStorage).toBeTruthy();
        expect(platform().appFocus).toBeTruthy();
    });
});
