import { beforeEach, describe, expect, it } from "vitest";
import { setLocale, translate as t } from "../i18n";
import { contacts as pt } from "../i18n/pt-BR/contacts";
import { contactChannel, contactOrigin, summarizeOrigins } from "./contactOrigin";

describe("contact origin presentation", () => {
    beforeEach(() => setLocale("en-US"));

    it("pairs WhatsApp with readable text and theme tokens", () => {
        expect(contactOrigin({ kind: " WhatsApp ", label: " Sales " }, t)).toEqual({
            icon: "whatsapp",
            color: "pop/success",
            lightCardColor: "pop/success-text-card",
            type: "WhatsApp",
            text: "WhatsApp · Sales",
        });
    });

    it("uses a neutral channel without exposing unknown kind codes", () => {
        expect(contactOrigin({ kind: "future", label: "Support" }, t)).toMatchObject({
            icon: "channel",
            color: "pop/text-muted",
            lightCardColor: "pop/text-muted-card",
            text: "Channel · Support",
        });
        expect(contactOrigin({ kind: null }, t).text).toBe("Channel");
    });

    it("keeps every origin accessible in server order", () => {
        const origins = [{ kind: "whatsapp", label: "WhatsApp" }, { label: "Sales" }, { label: "Support" }];
        expect(summarizeOrigins(origins, t)).toMatchObject({
            primary: { text: "WhatsApp" },
            more: "+2",
            accessibilityLabel: "WhatsApp, Channel · Sales, Channel · Support",
        });
        expect(summarizeOrigins(origins.slice(0, 1), t).more).toBe("");
        expect(summarizeOrigins(null, t)).toEqual({ primary: null, more: "", accessibilityLabel: "No known origin" });
    });

    it("formats the line separately from the assistant and connection state", () => {
        const line = contactChannel({
            kind: "whatsapp", identifier: "5511912345678", label: "Sales",
            ownerType: "assistant", ownerName: "Sam", connectionState: "connected",
        }, t);
        expect(line.accessibilityLabel).toBe("WhatsApp, +55 (11) 91234-5678, Sales, Assistant · Sam, Connected");
    });

    it.each(["123456789012345@lid", "ext-12345678", "12", "1234567890123456"])(
        "preserves non-phone identifiers like %s", identifier => {
            expect(contactChannel({ kind: "whatsapp", identifier }, t).identifier).toBe(identifier);
        },
    );

    it("never formats an arbitrary integration ID as a phone", () => {
        expect(contactChannel({ kind: "future", identifier: "5511912345678" }, t).identifier).toBe("5511912345678");
    });

    it("keeps available owner information without guessing missing fields", () => {
        expect(contactChannel({ identifier: " ", label: " Sales ", ownerType: "assistant" }, t))
            .toMatchObject({ identifier: "Sales", owner: "Assistant" });
        expect(contactChannel({ ownerType: "future", ownerName: "Sam" }, t).owner).toBe("Sam");
        expect(contactChannel({ ownerName: " ", connectionState: "future" }, t)).toMatchObject({
            identifier: "Identifier unavailable", owner: "Owner unavailable", connection: "Connection status unavailable",
        });
    });

    it("uses the active locale for internal users and connection labels", () => {
        setLocale("pt-BR");
        expect(contactChannel({ ownerType: "user", ownerName: "Alex", connectionState: "disconnected" }, t))
            .toMatchObject({ type: pt.integrationUnknown, owner: pt.userNamed.replace("{name}", "Alex"),
                connection: pt.channelDisconnected });
        expect(contactChannel({ ownerType: "user", connectionState: "connecting" }, t))
            .toMatchObject({ owner: pt.internalUser, connection: pt.connecting });
    });
});
