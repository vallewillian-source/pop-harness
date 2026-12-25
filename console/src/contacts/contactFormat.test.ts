import { describe, expect, it } from "vitest";
import { formatContactDate, formatContactDateTime, formatContactPhone } from "./contactFormat";

describe("formatContactPhone", () => {
    it("formats a Brazilian mobile number", () => {
        expect(formatContactPhone("5511912345678")).toBe("+55 (11) 91234-5678");
        expect(formatContactPhone("+55 11 91234-5678")).toBe("+55 (11) 91234-5678");
    });

    it("formats a Brazilian landline number", () => {
        expect(formatContactPhone("551123456789")).toBe("+55 (11) 2345-6789");
    });

    it("prefixes a foreign number with +", () => {
        expect(formatContactPhone("14155552671")).toBe("+14155552671");
        expect(formatContactPhone("+44 20 7946 0958")).toBe("+442079460958");
    });

    it("keeps values that are not phone numbers untouched", () => {
        expect(formatContactPhone("contact@example.com")).toBe("contact@example.com");
        expect(formatContactPhone("123")).toBe("123");
        expect(formatContactPhone(null)).toBe("");
        expect(formatContactPhone(undefined)).toBe("");
        expect(formatContactPhone("  ")).toBe("");
    });
});

describe("contact dates", () => {
    const instant = new Date(2026, 10, 24, 15, 30, 0);

    it("formats dates in the person's locale", () => {
        expect(formatContactDate(instant, "pt-BR")).toBe("24/11/2026");
        expect(formatContactDate(instant, "en-US")).toBe("11/24/2026");
    });

    it("formats date and time in the person's locale", () => {
        expect(formatContactDateTime(instant, "pt-BR")).toContain("24/11/2026");
        expect(formatContactDateTime(instant, "pt-BR")).toContain("15:30");
        expect(formatContactDateTime(instant, "en-US")).toContain("11/24/2026");
    });

    it("accepts millisecond timestamps and ISO strings", () => {
        expect(formatContactDate(instant.getTime(), "pt-BR")).toBe("24/11/2026");
        expect(formatContactDate(instant.toISOString(), "pt-BR")).toBe("24/11/2026");
    });

    it("returns empty for an invalid date", () => {
        expect(formatContactDate("not-a-date", "pt-BR")).toBe("");
        expect(formatContactDateTime("not-a-date", "en-US")).toBe("");
    });
});
