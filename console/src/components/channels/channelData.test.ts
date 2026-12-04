import { describe, expect, it } from "vitest";
import type { Integration } from "../../api/integrations";
import {
    isConnected,
    isSiteKind,
    isWhatsappKind,
    siteUrl,
    whatsappInstance,
    whatsappPhone,
} from "./channelData";
import { siteHref, snippetFor } from "./EssentialChannels";

function integration(overrides: Partial<Integration> = {}): Integration {
    return {
        id: "int-1",
        kind: "whatsapp",
        status: "active",
        connection_state: "disconnected",
        version: 1,
        has_secret: false,
        ["configuration"]: {},
        ...overrides,
    };
}

describe("channelData", () => {
    it("classifies WhatsApp and site kinds without case sensitivity", () => {
        expect(isWhatsappKind("WhatsApp")).toBe(true);
        expect(isWhatsappKind("webchat")).toBe(false);
        expect(isSiteKind("web-chat")).toBe(true);
        expect(isSiteKind("SITE")).toBe(true);
        expect(isSiteKind("whatsapp")).toBe(false);
    });

    it("reads phone, instance and site URL from the integration configuration", () => {
        const channel = integration({
            ["configuration"]: {
                phone: "(11) 99999-8888",
                instance: "clinica_aurora_bia",
                public_url: "chat.auroraclinic.example",
            },
        });
        expect(whatsappPhone(channel)).toBe("(11) 99999-8888");
        expect(whatsappInstance(channel)).toBe("clinica_aurora_bia");
        expect(siteUrl(channel)).toBe("chat.auroraclinic.example");
    });

    it("prefers the first configured phone and ignores empty values", () => {
        const channel = integration({
            ["configuration"]: { phone: "", ["telefone"]: "(11) 98888-7777", ["numero"]: "11999998888" },
        });
        expect(whatsappPhone(channel)).toBe("(11) 98888-7777");
    });

    it("only treats connected as connected", () => {
        expect(isConnected(integration({ connection_state: "connected" }))).toBe(true);
        expect(isConnected(integration({ connection_state: "awaiting_scan" }))).toBe(false);
    });
});

describe("site embed", () => {
    it("normalizes the public URL before opening or embedding", () => {
        expect(siteHref("chat.auroraclinic.example")).toBe(
            "https://chat.auroraclinic.example",
        );
        expect(siteHref("https://chat.auroraclinic.example/")).toBe(
            "https://chat.auroraclinic.example/",
        );
    });

    it("builds the snippet without duplicating the protocol", () => {
        expect(snippetFor("https://chat.auroraclinic.example/", "bia-attendant")).toBe(
            '<script src="https://chat.auroraclinic.example/widget.js"\n  data-assistant="bia-attendant" async></script>',
        );
    });
});
