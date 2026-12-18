import { describe, expect, it } from "vitest";
import type { Integration } from "../../api/integrations";
import {
    findConnectedNumberConflict,
    normalizePhoneDigits,
} from "./whatsappNumber";

function integration(
    id: string,
    state: string,
    phone: string,
    options: { kind?: string; agentId?: string | null } = {},
): Integration {
    return {
        id,
        agent_id: options.agentId === undefined ? "agent_1" : options.agentId,
        kind: options.kind ?? "whatsapp",
        status: "active",
        connection_state: state,
        version: 1,
        has_secret: true,
        configuration: phone === "" ? {} : { phone },
    };
}

describe("normalizePhoneDigits", () => {
    it("keeps only digits of formatted and raw numbers", () => {
        expect(normalizePhoneDigits("+55 (21) 97390-0086")).toBe("5521973900086");
        expect(normalizePhoneDigits("5521973900086")).toBe("5521973900086");
        expect(normalizePhoneDigits(null)).toBe("");
    });
});

describe("findConnectedNumberConflict", () => {
    it("finds another connected WhatsApp integration with the same digits", () => {
        const holder = integration("int_holder", "connected", "+55 (21) 97390-0086");
        const current = integration("int_current", "connected", "5521973900086");
        expect(
            findConnectedNumberConflict([current, holder], "int_current", "5521973900086"),
        ).toEqual(holder);
    });

    it("ignores the current integration, disconnected channels and other kinds", () => {
        const integrations = [
            integration("int_current", "connected", "5521973900086"),
            integration("int_off", "disconnected", "5521973900086"),
            integration("int_site", "connected", "5521973900086", { kind: "webchat" }),
        ];
        expect(
            findConnectedNumberConflict(integrations, "int_current", "5521973900086"),
        ).toBeNull();
    });

    it("does not match different numbers or an empty phone", () => {
        const integrations = [integration("int_other", "connected", "5511999990000")];
        expect(
            findConnectedNumberConflict(integrations, "int_current", "5521973900086"),
        ).toBeNull();
        expect(
            findConnectedNumberConflict(integrations, "int_current", "   "),
        ).toBeNull();
    });
});
