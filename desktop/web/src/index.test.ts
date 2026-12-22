import { describe, expect, it } from "vitest";
import { joinOrigin, trimTrailingSlash } from "./index.js";

describe("trimTrailingSlash", () => {
    it("removes trailing slashes", () => {
        expect(trimTrailingSlash("http://127.0.0.1:7480/")).toBe("http://127.0.0.1:7480");
        expect(trimTrailingSlash("http://127.0.0.1:7480///")).toBe("http://127.0.0.1:7480");
        expect(trimTrailingSlash("http://127.0.0.1:7480")).toBe("http://127.0.0.1:7480");
    });
});

describe("joinOrigin", () => {
    it("joins origin and path with one slash", () => {
        expect(joinOrigin("/healthz", "http://127.0.0.1:7480/")).toBe("http://127.0.0.1:7480/healthz");
        expect(joinOrigin("healthz", "http://127.0.0.1:7480")).toBe("http://127.0.0.1:7480/healthz");
        expect(joinOrigin("", "http://127.0.0.1:7480/")).toBe("http://127.0.0.1:7480");
    });
});
