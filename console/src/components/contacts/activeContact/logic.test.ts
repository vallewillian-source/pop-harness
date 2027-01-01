import { describe, expect, it } from "vitest";
import type { ActiveContactSection } from "../../../api/activeContact";
import type { Person } from "../../../extensions/registry";
import {
    activeContactConversationPath,
    activeContactInternalPath,
    activeContactLineMissing,
    activeContactLookupKey,
    activeContactOpenedPath,
    activeContactPickerLabels,
    activeContactResultNeedsLine,
    buildActiveContactPicker,
    shortAttendantName,
} from "./logic";

const PEOPLE: readonly Person[] = [
    { actorId: "user:leo", name: "Leo Mendes", email: "leo@example.com" },
    { actorId: "user:bia", name: "Bia Costa" },
];

const SECTIONS: readonly ActiveContactSection[] = [
    {
        source: "org",
        label: "Company contacts",
        items: [
            {
                target: { kind: "contact", id: "ct_1" },
                name: "Juliana Prado",
                phone: "+55 11 98765-4321",
                avatar_url: null,
                origins: [{ kind: "whatsapp", label: "WhatsApp" }],
            },
            {
                target: { kind: "contact", id: "ct_2" },
                name: "Juliana Prado",
                phone: "+55 11 98765-4321",
                avatar_url: null,
                origins: [{ kind: "whatsapp", label: "WhatsApp" }],
            },
        ],
        next_cursor: null,
    },
    {
        source: "int_wa",
        label: "WhatsApp",
        items: [
            {
                target: { kind: "channel_contact", id: "cc_1" },
                name: "Juliana Prado",
                phone: "+55 11 98765-4321",
                avatar_url: null,
                origins: [{ kind: "whatsapp", label: "WhatsApp" }],
            },
            {
                target: { kind: "channel_contact", id: "cc_2" },
                name: "Rafael Ferreira",
                phone: null,
                avatar_url: null,
                origins: [{ kind: "site", label: "rafael@example.com" }],
            },
        ],
        next_cursor: null,
    },
];

describe("active contact paths", () => {
    it("builds conversation, personal line and internal paths", () => {
        expect(activeContactConversationPath("org/1", "conv 1", false)).toBe(
            "/orgs/org%2F1/inbox/conv%201",
        );
        expect(activeContactConversationPath("org 1", "conv_1", true)).toBe(
            "/orgs/org%201/inbox/internal/line/conv_1",
        );
        expect(activeContactInternalPath("org 1", "conv_1")).toBe(
            "/orgs/org%201/inbox/internal/conv_1",
        );
        expect(
            activeContactOpenedPath("org 1", {
                kind: "conversation",
                conversationId: "conv_1",
                outcome: "created",
                personal: false,
            }),
        ).toBe("/orgs/org%201/inbox/conv_1");
        expect(
            activeContactOpenedPath("org 1", { kind: "internal", conversationId: "conv_2" }),
        ).toBe("/orgs/org%201/inbox/internal/conv_2");
    });
});

describe("active contact picker view", () => {
    it("groups team, company and channels and drops repeated people", () => {
        const view = buildActiveContactPicker({
            people: PEOPLE,
            sections: SECTIONS,
            target: null,
            teamLabel: "Team",
            orgLabel: "Company contacts",
        });
        expect(view.sections.map((section) => section.label)).toEqual([
            "Team",
            "Company contacts",
            "WhatsApp",
        ]);
        expect(view.sections[0]?.options.map((option) => option.label)).toEqual([
            "Leo Mendes",
            "Bia Costa",
        ]);
        expect(view.sections[1]?.options).toHaveLength(1);
        expect(view.sections[2]?.options.map((option) => option.label)).toEqual([
            "Rafael Ferreira",
        ]);
        expect(view.sections[2]?.options[0]?.description).toBe("rafael@example.com");
        expect(view.lookup.get(activeContactLookupKey("org", "contact:ct_1"))).toMatchObject({
            kind: "item",
            item: { name: "Juliana Prado" },
        });
    });

    it("excludes the current actor, keeps selected flags and resolves colleague options", () => {
        const view = buildActiveContactPicker({
            people: PEOPLE,
            sections: SECTIONS,
            target: { kind: "colleague", actorId: "user:bia", name: "Bia Costa", existingDirect: false },
            currentActorId: "user:leo",
            teamLabel: "Team",
            orgLabel: "Company contacts",
        });
        const team = view.sections[0];
        expect(team?.options.map((option) => option.id)).toEqual(["user:bia"]);
        expect(team?.options[0]?.selected).toBe(true);
        expect(view.lookup.get(activeContactLookupKey("team", "user:bia"))).toEqual({
            kind: "colleague",
            actorId: "user:bia",
            name: "Bia Costa",
        });
    });
});

describe("active contact picker labels and helpers", () => {
    it("maps the catalogue to picker labels including plural results", () => {
        const labels = activeContactPickerLabels((key) => key);
        expect(labels.resultsCount(1)).toBe("activeContact.resultsCountOne");
        expect(labels.resultsCount(2)).toBe("activeContact.resultsCountMany");
        expect(labels.usePhone("+55 11 91234-5678")).toBe("activeContact.usePhone");
        expect(labels.placeholder).toBe("activeContact.targetPlaceholder");
    });

    it("detects when a line still has to be chosen", () => {
        const channel = {
            integration_id: "int_1",
            label: "Line",
            personal_line: false,
            selected: false,
        };
        expect(activeContactLineMissing([channel], null)).toBe(true);
        expect(activeContactLineMissing([channel], "int_1")).toBe(false);
        expect(activeContactLineMissing([], null)).toBe(false);
        expect(activeContactResultNeedsLine({ channels: [channel] } as never)).toBe(true);
        expect(
            activeContactResultNeedsLine({ channels: [{ ...channel, selected: true }] } as never),
        ).toBe(false);
    });

    it("takes the short attendant name from the first word", () => {
        expect(shortAttendantName("  Bruno Silva ")).toBe("Bruno");
        expect(shortAttendantName("")).toBe("");
    });
});
