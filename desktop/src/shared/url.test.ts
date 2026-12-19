import { describe, expect, it } from "vitest";
import { normalizeServerInput, type ServerInputWarning } from "./url";

const accepted: Array<{ input: string; origin: string; warning?: ServerInputWarning }> = [
    { input: "localhost", origin: "http://localhost" },
    { input: "localhost:8080", origin: "http://localhost:8080" },
    { input: "  localhost:8080  ", origin: "http://localhost:8080" },
    { input: "localhost:1", origin: "http://localhost:1" },
    { input: "localhost:65535", origin: "http://localhost:65535" },
    { input: "localhost:8080/", origin: "http://localhost:8080" },
    { input: "127.0.0.1", origin: "http://127.0.0.1" },
    { input: "127.0.0.1:18491", origin: "http://127.0.0.1:18491" },
    { input: "127.0.0.1:18491/", origin: "http://127.0.0.1:18491" },
    { input: "[::1]", origin: "http://[::1]" },
    { input: "[::1]:18491", origin: "http://[::1]:18491" },
    { input: "[::1]:18491/", origin: "http://[::1]:18491" },
    { input: "192.168.0.10:8080", origin: "http://192.168.0.10:8080", warning: "insecure_http" },
    { input: "10.0.0.5", origin: "http://10.0.0.5", warning: "insecure_http" },
    { input: "172.20.1.1:9000", origin: "http://172.20.1.1:9000", warning: "insecure_http" },
    { input: "169.254.1.2", origin: "http://169.254.1.2", warning: "insecure_http" },
    { input: "100.64.0.1", origin: "http://100.64.0.1", warning: "insecure_http" },
    { input: "[fd00::1]:8080", origin: "http://[fd00::1]:8080", warning: "insecure_http" },
    { input: "[fe80::1]", origin: "http://[fe80::1]", warning: "insecure_http" },
    { input: "example.com", origin: "https://example.com" },
    { input: "example.com:8443", origin: "https://example.com:8443" },
    { input: "EXAMPLE.COM", origin: "https://example.com" },
    { input: "sub.example.com:8443", origin: "https://sub.example.com:8443" },
    { input: "https://example.com", origin: "https://example.com" },
    { input: "HTTPS://Example.COM:443/", origin: "https://example.com" },
    { input: "http://localhost:8080/", origin: "http://localhost:8080" },
    { input: "http://127.0.0.1:18491", origin: "http://127.0.0.1:18491" },
    { input: "https://127.0.0.1:18491", origin: "https://127.0.0.1:18491" },
    { input: "http://192.168.1.20:8080", origin: "http://192.168.1.20:8080", warning: "insecure_http" },
    { input: "http://example.com", origin: "http://example.com", warning: "insecure_http" },
    { input: "HTTP://Example.COM", origin: "http://example.com", warning: "insecure_http" },
    { input: "8.8.8.8", origin: "https://8.8.8.8" },
    { input: "172.32.0.1", origin: "https://172.32.0.1" },
    { input: "my-server:9000", origin: "https://my-server:9000" },
    { input: "http://localhost", origin: "http://localhost" },
];

const refused: Array<{ input: string; code: string }> = [
    { input: "", code: "empty" },
    { input: "   ", code: "empty" },
    { input: "local host", code: "invalid_input" },
    { input: "http://exa mple.com", code: "invalid_input" },
    { input: "ftp://example.com", code: "invalid_scheme" },
    { input: "ws://example.com", code: "invalid_scheme" },
    { input: "file:///etc/passwd", code: "invalid_scheme" },
    { input: "http://example.com/path", code: "path_not_allowed" },
    { input: "example.com/path", code: "path_not_allowed" },
    { input: "http://example.com//", code: "path_not_allowed" },
    { input: "http://example.com/./", code: "path_not_allowed" },
    { input: "http://example.com/?q=1", code: "query_not_allowed" },
    { input: "example.com?q=1", code: "query_not_allowed" },
    { input: "http://example.com/#frag", code: "fragment_not_allowed" },
    { input: "example.com#frag", code: "fragment_not_allowed" },
    { input: "http://user:pass@example.com", code: "credentials_not_allowed" },
    { input: "user@example.com", code: "credentials_not_allowed" },
    { input: "http://", code: "invalid_host" },
    { input: "http://:8080", code: "invalid_host" },
    { input: "http://[::1", code: "invalid_host" },
    { input: "http://[zz::1]", code: "invalid_host" },
    { input: "http://999.1.1.1", code: "invalid_host" },
    { input: "http://example..com", code: "invalid_host" },
    { input: "http://-example.com", code: "invalid_host" },
    { input: "::1", code: "invalid_host" },
    { input: "localhost:0", code: "invalid_port" },
    { input: "localhost:65536", code: "invalid_port" },
    { input: "localhost:abc", code: "invalid_port" },
    { input: "localhost:", code: "invalid_port" },
    { input: "http://localhost:99999", code: "invalid_port" },
    { input: "http://example.com:port", code: "invalid_port" },
];

describe("normalizeServerInput", () => {
    it.each(accepted)("normalizes $input to $origin", ({ input, origin, warning }) => {
        const result = normalizeServerInput(input);
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect(result.origin).toBe(origin);
            expect(result.warning).toBe(warning);
        }
    });

    it.each(refused)("refuses $input with $code", ({ input, code }) => {
        const result = normalizeServerInput(input);
        expect(result).toEqual({ ok: false, code });
    });

    it("covers at least twenty accepted cases and twenty refused cases", () => {
        expect(accepted.length).toBeGreaterThanOrEqual(20);
        expect(refused.length).toBeGreaterThanOrEqual(20);
    });

    it("returns no warning property for https origins", () => {
        const result = normalizeServerInput("https://example.com");
        expect(result.ok).toBe(true);
        if (result.ok) {
            expect("warning" in result).toBe(false);
        }
    });

    it("warns for plain http on a non-loopback LAN host", () => {
        const result = normalizeServerInput("http://10.1.2.3:8080");
        expect(result).toEqual({ ok: true, origin: "http://10.1.2.3:8080", warning: "insecure_http" });
    });

    it("returns a one-line warning code for plain http on a public host", () => {
        const result = normalizeServerInput("http://example.com");
        expect(result).toEqual({ ok: true, origin: "http://example.com", warning: "insecure_http" });
    });
});
