import { Linking } from "react-native";
import type { ContactDetail } from "@console/api/contacts";
import {
    contactChannelName,
    conversationStatusKey,
    copyablePhone,
    hasContactDetails,
    isWebLink,
    openContactLink,
    parseContactDetails,
    recentConversations,
} from "./contactDetailsData";

type ContactConversation = ContactDetail["conversations"][number];
type ContactOriginDetail = ContactDetail["origins"][number];

const ORIGINS: ContactOriginDetail[] = [
    {
        integration_id: "int_shop",
        label: "Shop",
        kind: "whatsapp",
        name: "Alice Shop",
        first_contact_at: 1,
        last_contact_at: 2,
    },
];

function conversation(id: string, overrides: Partial<ContactConversation> = {}): ContactConversation {
    return {
        id,
        channel: "whatsapp",
        integration_id: "int_shop",
        status: "open",
        last_message_at: 100,
        created_at: 50,
        ...overrides,
    };
}

describe("contact details data", () => {
    it("parses the stored details JSON and drops empty fields", () => {
        expect(
            parseContactDetails({
                version: 1,
                about: "  Support hours  ",
                business: {
                    email: "contact@example.com",
                    website: ["https://example.com", "not a link", ""],
                    description: "Fictional shop",
                    category: "Retail",
                },
            }),
        ).toEqual({
            about: "Support hours",
            email: "contact@example.com",
            websites: ["https://example.com", "not a link"],
            description: "Fictional shop",
        });
        expect(
            parseContactDetails({
                version: 1,
                business: { email: "only@example.com", website: "https://single.example" },
            }),
        ).toEqual({
            about: "",
            email: "only@example.com",
            websites: ["https://single.example"],
            description: "",
        });
    });

    it("rejects malformed details and unknown versions", () => {
        const empty = { about: "", email: "", websites: [], description: "" };
        expect(parseContactDetails(null)).toEqual(empty);
        expect(parseContactDetails("text")).toEqual(empty);
        expect(parseContactDetails({ version: 2, about: "ignored" })).toEqual(empty);
        expect(parseContactDetails({ version: 1, about: 42, business: [] })).toEqual(empty);
        expect(hasContactDetails(parseContactDetails({ version: 1 }))).toBe(false);
        expect(
            hasContactDetails(parseContactDetails({ version: 1, about: "Support hours" })),
        ).toBe(true);
    });

    it("accepts only http and https as external links", async () => {
        expect(isWebLink("https://example.com/path")).toBe(true);
        expect(isWebLink("http://example.com")).toBe(true);
        expect(isWebLink("javascript:alert(1)")).toBe(false);
        expect(isWebLink("mailto:contact@example.com")).toBe(false);
        expect(isWebLink("ftp://example.com")).toBe(false);
        expect(isWebLink("https://")).toBe(false);
        expect(isWebLink("https://example.com/\nline")).toBe(false);
        expect(isWebLink("")).toBe(false);

        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        await expect(openContactLink("https://example.com")).resolves.toBe(true);
        expect(openURL).toHaveBeenCalledWith("https://example.com");
        await expect(openContactLink("javascript:alert(1)")).resolves.toBe(false);
        expect(openURL).toHaveBeenCalledTimes(1);
        openURL.mockRestore();
    });

    it("returns false when the system cannot open the link", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockRejectedValue(new Error("no app"));
        await expect(openContactLink("https://example.com")).resolves.toBe(false);
        openURL.mockRestore();
    });

    it("names the conversation channel from the origin or the catalog", () => {
        const translate = (key: string) =>
            key === "inbox.channelSite" ? "Site" : key === "inbox.channelWhatsapp" ? "WhatsApp" : key;
        expect(contactChannelName(ORIGINS, conversation("c1"), translate)).toBe("Shop");
        expect(
            contactChannelName(
                ORIGINS,
                conversation("c2", { integration_id: "int_other", channel: "site" }),
                translate,
            ),
        ).toBe("Site");
        expect(
            contactChannelName(
                ORIGINS,
                conversation("c3", { integration_id: null, channel: "custom" }),
                translate,
            ),
        ).toBe("custom");
    });

    it("maps statuses, limits recent conversations and trims the phone", () => {
        expect(conversationStatusKey("open")).toBe("contacts.conversationStatusOpen");
        expect(conversationStatusKey("transferred")).toBe("contacts.conversationStatusTransferred");
        expect(conversationStatusKey("closed")).toBe("contacts.conversationStatusClosed");
        expect(conversationStatusKey("unknown")).toBeNull();
        const many = Array.from({ length: 7 }, (_, index) => conversation(`c${index}`));
        expect(recentConversations(many).map((item) => item.id)).toEqual([
            "c0",
            "c1",
            "c2",
            "c3",
            "c4",
        ]);
        expect(copyablePhone(" 5511900000000 ")).toBe("5511900000000");
        expect(copyablePhone(null)).toBe("");
    });
});
