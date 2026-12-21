import { Linking } from "react-native";
import { openExternalLink, safeLinkTarget } from "./links";

describe("safeLinkTarget", () => {
    it("accepts http, https, mailto and tel targets", () => {
        expect(safeLinkTarget("https://example.com/path?q=1")).toBe("https://example.com/path?q=1");
        expect(safeLinkTarget("http://example.com")).toBe("http://example.com");
        expect(safeLinkTarget("mailto:team@example.com")).toBe("mailto:team@example.com");
        expect(safeLinkTarget("tel:+551100000000")).toBe("tel:+551100000000");
        expect(safeLinkTarget("  HTTPS://EXAMPLE.COM  ")).toBe("HTTPS://EXAMPLE.COM");
    });

    it("rejects every other scheme and empty values", () => {
        expect(safeLinkTarget(undefined)).toBeNull();
        expect(safeLinkTarget("")).toBeNull();
        expect(safeLinkTarget("   ")).toBeNull();
        expect(safeLinkTarget("javascript:alert(1)")).toBeNull();
        expect(safeLinkTarget("JavaScript:alert(1)")).toBeNull();
        expect(safeLinkTarget("data:text/html,hi")).toBeNull();
        expect(safeLinkTarget("data:image/png;base64,AAAA")).toBeNull();
        expect(safeLinkTarget("ftp://example.com")).toBeNull();
        expect(safeLinkTarget("file:///etc/passwd")).toBeNull();
        expect(safeLinkTarget("vbscript:msgbox(1)")).toBeNull();
        expect(safeLinkTarget("/relative/path")).toBeNull();
        expect(safeLinkTarget("//example.com")).toBeNull();
    });

    it("rejects control characters", () => {
        expect(safeLinkTarget("https://example.com/\nmalicious")).toBeNull();
        expect(safeLinkTarget("https://example.com/\tpath")).toBeNull();
        expect(safeLinkTarget("https://example.com/\u0000")).toBeNull();
    });
});

describe("openExternalLink", () => {
    beforeEach(() => {
        jest.clearAllMocks();
    });

    afterEach(() => {
        jest.restoreAllMocks();
    });

    it("opens safe targets with Linking", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        await expect(openExternalLink("https://example.com")).resolves.toBe(true);
        expect(openURL).toHaveBeenCalledWith("https://example.com");
        await expect(openExternalLink("mailto:a@example.com")).resolves.toBe(true);
        expect(openURL).toHaveBeenCalledWith("mailto:a@example.com");
    });

    it("never opens unsafe targets", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        await expect(openExternalLink("javascript:alert(1)")).resolves.toBe(false);
        await expect(openExternalLink("data:text/html,hi")).resolves.toBe(false);
        expect(openURL).not.toHaveBeenCalled();
    });

    it("reports a failed open without throwing", async () => {
        jest.spyOn(Linking, "openURL").mockRejectedValue(new Error("no handler"));
        await expect(openExternalLink("tel:+551100000000")).resolves.toBe(false);
    });
});
