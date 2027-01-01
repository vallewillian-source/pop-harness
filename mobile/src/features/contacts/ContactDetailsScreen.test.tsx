jest.setTimeout(20_000);
jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("@console/hooks/useAvatarSource", () => ({
    useAvatarSource: jest.fn(() => null),
}));

const mockClipboard = { setStringAsync: jest.fn(async (_text: string) => true) };
jest.mock("expo-clipboard", () => ({
    setStringAsync: (text: string) => mockClipboard.setStringAsync(text),
}));

const mockPush = jest.fn();
const mockBack = jest.fn();
const mockReplace = jest.fn();
const mockRouter = {
    push: mockPush,
    back: mockBack,
    replace: mockReplace,
    canGoBack: jest.fn(() => true),
};
const mockParams: { orgId?: string; contactId?: string } = {};
jest.mock("expo-router", () => ({
    useRouter: () => mockRouter,
    useLocalSearchParams: () => mockParams,
}));

const mockSessionState = { canWrite: true };
jest.mock("../../session", () => ({
    useSession: () => ({ canWrite: mockSessionState.canWrite }),
}));

import "../../ui/testMocks";
import { render, fireEvent, screen, waitFor } from "@testing-library/react-native";
import { Linking } from "react-native";
import { configurePlatform } from "@console/platform";
import type { ContactDetail } from "@console/api/contacts";
import { setToken } from "@console/api/client";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { formatContactDate, formatContactDateTime, formatContactPhone } from "@console/contacts/contactFormat";
import { FakeServer } from "@console/testing/server";
import { setLocale, translate } from "../../i18n";
import { flattenedStyle, positiveBorderWidths } from "../../ui/testStyles";
import { renderWithTheme } from "../../ui/testUtils";
import { ThemeProvider } from "../../theme";
import { ContactDetailsScreen } from "./ContactDetailsScreen";
import ContactDetailsRoute from "../../../app/orgs/[orgId]/contacts/[contactId]";
import { resetContactsCapabilityCache } from "./contactsCapability";

jest.mock(
    "vitest",
    () => {
        const originals = new Map<string, { present: boolean; value: unknown }>();
        return {
            vi: {
                fn: jest.fn,
                stubGlobal(name: string, value: unknown) {
                    if (!originals.has(name)) {
                        originals.set(name, {
                            present: name in globalThis,
                            value: (globalThis as Record<string, unknown>)[name],
                        });
                    }
                    (globalThis as Record<string, unknown>)[name] = value;
                },
                unstubAllGlobals() {
                    for (const [name, entry] of originals) {
                        if (entry.present) {
                            (globalThis as Record<string, unknown>)[name] = entry.value;
                        } else {
                            delete (globalThis as Record<string, unknown>)[name];
                        }
                    }
                    originals.clear();
                },
            },
        };
    },
    { virtual: true },
);

const ORG = "org_screen";
const CONTACT_ID = "ct_1";
const CAPABILITIES_PATH = `/admin/v1/orgs/${ORG}/capabilities`;
const MEMBERS_PATH = `/admin/v1/orgs/${ORG}/members`;
const ACTIVE_CONTACT_PATH = `/admin/v1/orgs/${ORG}/active-contact`;
const ACTIVE_CONTACT_CHECK_PATH = `${ACTIVE_CONTACT_PATH}/check`;
const INTERNAL_CONVERSATIONS_PATH = `/admin/v1/orgs/${ORG}/internal-conversations`;
const NOW = new Date(2026, 10, 24, 15, 30, 0).getTime();
const FIRST = new Date(2025, 0, 10, 9, 0, 0).getTime();
const LAST = new Date(2026, 10, 20, 18, 15, 0).getTime();

function makeDetail(overrides: Partial<ContactDetail> = {}): ContactDetail {
    return {
        id: CONTACT_ID,
        name: "Alice Novak",
        letter: "A",
        phone: "5511900000001",
        avatar_version: "v1",
        integration_id: null,
        origins: [
            {
                integration_id: "int_shop",
                label: "Fictional Shop",
                kind: "whatsapp",
                name: "Alice Shop",
                first_contact_at: FIRST,
                last_contact_at: LAST,
            },
            {
                integration_id: null,
                label: "Removed channel",
                kind: "whatsapp",
                name: null,
                first_contact_at: FIRST,
                last_contact_at: LAST,
            },
        ],
        first_contact_at: FIRST,
        last_contact_at: LAST,
        updated_at: NOW,
        details: {
            version: 1,
            about: "Support hours",
            business: {
                email: "contact@example.com",
                website: [
                    "https://example.com",
                    "javascript:alert(1)",
                    "plain.example",
                    "mailto:contact@example.com",
                ],
                description: "Fictional shop",
                category: "Retail",
            },
        },
        details_at: NOW,
        conversations: [
            { id: "conv_1", channel: "whatsapp", integration_id: "int_shop", status: "open", last_message_at: LAST, created_at: FIRST },
            { id: "conv_2", channel: "whatsapp", integration_id: null, status: "closed", last_message_at: null, created_at: FIRST },
            { id: "conv_3", channel: "site", integration_id: null, status: "transferred", last_message_at: LAST, created_at: FIRST },
            { id: "conv_4", channel: "whatsapp", integration_id: "int_shop", status: "open", last_message_at: LAST, created_at: FIRST },
            { id: "conv_5", channel: "whatsapp", integration_id: "int_shop", status: "open", last_message_at: LAST, created_at: FIRST },
            { id: "conv_6", channel: "whatsapp", integration_id: "int_shop", status: "open", last_message_at: LAST, created_at: FIRST },
        ],
        ...overrides,
    };
}

const serverState = { detail: makeDetail(), fail: false };

function installServer() {
    return new FakeServer()
        .respond("GET", `/admin/v1/orgs/${ORG}/contacts/${CONTACT_ID}`, () => {
            if (serverState.fail) {
                return { status: 500, body: { code: "boom", message: "boom" } };
            }
            return { status: 200, body: serverState.detail };
        })
        .install();
}

const MEMBERS_PAGE = {
    items: [
        {
            department_id: "dep_1",
            actor_ids: ["user:lia"],
            actors: [{ actor_id: "user:lia", display_name: "Lia Prado" }],
        },
    ],
    next_cursor: null,
};

function activeContactPreview() {
    return {
        contact: { name: "Alice Novak", phone: "5511900000001", avatar_url: null },
        channels: [
            {
                integration_id: "int_personal",
                label: "My WhatsApp",
                personal_line: true,
                selected: true,
            },
        ],
        existing: null,
        assistant: null,
        suggested: "create",
    };
}

function installConversationServer(options: {
    activeContact?: boolean;
    conversationId?: string;
    personal?: boolean;
    check?: () => Record<string, unknown>;
    openStatus?: number;
} = {}) {
    const activeContact = options.activeContact ?? true;
    const conversationId = options.conversationId ?? "cv_new";
    const personal = options.personal ?? true;
    const server = new FakeServer()
        .respond("GET", CAPABILITIES_PATH, () => ({
            status: 200,
            body: {
                contacts: { available: true },
                active_contact: { available: activeContact },
            },
        }))
        .respond("GET", MEMBERS_PATH, () => ({ status: 200, body: MEMBERS_PAGE }))
        .respond("GET", `/admin/v1/orgs/${ORG}/departments`, () => ({
            status: 200,
            body: { items: [] },
        }))
        .respond("GET", `/admin/v1/orgs/${ORG}/contacts/${CONTACT_ID}`, () => ({
            status: 200,
            body: serverState.detail,
        }))
        .respond("POST", ACTIVE_CONTACT_CHECK_PATH, () => ({
            status: 200,
            body: options.check?.() ?? activeContactPreview(),
        }))
        .respond("POST", ACTIVE_CONTACT_PATH, () => ({
            status: options.openStatus ?? 201,
            body: {
                conversation_id: conversationId,
                outcome: "created",
                personal,
            },
        }))
        .respond("POST", INTERNAL_CONVERSATIONS_PATH, () => ({
            status: 200,
            body: {
                id: "cv_internal",
                org_id: ORG,
                channel: "internal",
                title: null,
                type: "direct",
                created_by: "user:actor_1",
                participants: [
                    { actor_id: "user:actor_1", role: "creator", added_at: NOW },
                    { actor_id: "user:lia", role: "member", added_at: NOW },
                ],
                created_at: NOW,
                updated_at: NOW,
                last_message_at: null,
            },
        }));
    server.install();
    return server;
}

function openCalls(server: FakeServer) {
    return server.calls.filter(
        (call) => call.method === "POST" && call.url.endsWith(ACTIVE_CONTACT_PATH),
    );
}

function defaultFetch(input: string | URL | Request, init?: RequestInit) {
    return globalThis.fetch(input, init);
}

const mockAvatar = useAvatarSource as jest.Mock;

beforeEach(() => {
    setLocale("en-US");
    setToken("poph_test_token");
    mockClipboard.setStringAsync.mockReset();
    mockClipboard.setStringAsync.mockResolvedValue(true);
    mockPush.mockReset();
    mockBack.mockReset();
    mockReplace.mockReset();
    mockRouter.canGoBack.mockReset();
    mockRouter.canGoBack.mockReturnValue(true);
    mockParams.orgId = ORG;
    mockParams.contactId = CONTACT_ID;
    mockAvatar.mockReset();
    mockAvatar.mockReturnValue(null);
    mockSessionState.canWrite = true;
    resetContactsCapabilityCache();
    serverState.detail = makeDetail();
    serverState.fail = false;
    configurePlatform({ fetch: defaultFetch as never });
});

afterEach(() => {
    setToken(null);
});

describe("ContactDetailsScreen", () => {
    it("renders the contact hero, about, channels, recent conversations and update date", async () => {
        const openURL = jest.spyOn(Linking, "openURL").mockResolvedValue(undefined);
        installServer();
        const onBack = jest.fn();
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={onBack} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-detail-name")).toBeTruthy());
        expect(screen.getByTestId("contact-detail-name").props.children).toBe("Alice Novak");
        expect(screen.getByTestId("contact-detail-phone").props.children).toBe(
            formatContactPhone("5511900000001"),
        );
        expect(screen.getByTestId("contact-detail-avatar")).toBeTruthy();
        expect(flattenedStyle(screen.getByTestId("contact-detail-avatar").props.style).width).toBe(
            72,
        );
        expect(mockAvatar).toHaveBeenCalledWith({
            orgId: ORG,
            contactId: CONTACT_ID,
            version: "v1",
        });
        const newConversation = screen.getByTestId("contact-new-conversation");
        expect(newConversation.props.accessibilityLabel).toBe(
            translate("contacts.newConversation"),
        );
        expect(flattenedStyle(newConversation.props.style).minHeight).toBeGreaterThanOrEqual(44);
        expect(positiveBorderWidths(newConversation.props.style)).toEqual([]);
        expect(screen.queryByText(translate("contacts.openConversation"))).toBeNull();

        await fireEvent.press(screen.getByTestId("contact-copy-phone"));
        expect(mockClipboard.setStringAsync).toHaveBeenCalledWith("5511900000001");
        await waitFor(() => expect(screen.getByTestId("contact-copied")).toBeTruthy());
        expect(screen.getByTestId("contact-copied").props.children).toBe("Copied");
        const copyButton = screen.getByTestId("contact-copy-phone");
        expect(flattenedStyle(copyButton.props.style).minHeight).toBeGreaterThanOrEqual(44);
        expect(positiveBorderWidths(copyButton.props.style)).toEqual([]);

        expect(screen.getByTestId("contact-field-note").props.children).toBe("Support hours");
        expect(screen.getByTestId("contact-field-email").props.children).toBe(
            "contact@example.com",
        );
        expect(screen.getByTestId("contact-field-description").props.children).toBe(
            "Fictional shop",
        );
        expect(screen.getByTestId("contact-website-0").props.accessibilityLabel).toBe(
            "https://example.com",
        );
        expect(screen.getByTestId("contact-website-text-1").props.children).toBe(
            "javascript:alert(1)",
        );
        expect(screen.getByTestId("contact-website-text-2").props.children).toBe(
            "plain.example",
        );
        expect(screen.getByTestId("contact-website-text-3").props.children).toBe(
            "mailto:contact@example.com",
        );
        await fireEvent.press(screen.getByTestId("contact-website-0"));
        expect(openURL).toHaveBeenCalledWith("https://example.com");
        expect(openURL).toHaveBeenCalledTimes(1);
        openURL.mockRestore();

        expect(screen.getByTestId("contact-origin-label-0").props.children).toBe(
            "WhatsApp · Fictional Shop",
        );
        expect(screen.getByText("+1").props.accessibilityLabel).toBe(
            "WhatsApp · Fictional Shop, WhatsApp · Removed channel",
        );
        expect(screen.getByTestId("contact-origin-name-0").props.children).toBe("Alice Shop");
        expect(screen.getByTestId("contact-origin-first-0").props.children).toBe(
            formatContactDate(FIRST, "en-US"),
        );
        expect(screen.getByTestId("contact-origin-last-0").props.children).toBe(
            formatContactDate(LAST, "en-US"),
        );
        expect(screen.getByTestId("contact-origin-label-1").props.children).toBe(
            "WhatsApp · Removed channel",
        );
        expect(screen.queryByTestId("contact-origin-name-1")).toBeNull();

        expect(screen.getByTestId("contact-conversation-conv_1")).toBeTruthy();
        expect(screen.getByTestId("contact-conversation-channel-conv_1").props.children).toBe(
            "Fictional Shop",
        );
        expect(screen.getByTestId("contact-conversation-channel-conv_3").props.children).toBe(
            "Site",
        );
        expect(screen.getByTestId("contact-conversation-conv_5")).toBeTruthy();
        expect(screen.queryByTestId("contact-conversation-conv_6")).toBeNull();
        await fireEvent.press(screen.getByTestId("contact-conversation-conv_1"));
        expect(mockPush).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/conv_1`);

        expect(screen.getByTestId("contact-updated-at").props.children).toBe(
            translate("contacts.updatedAt", {
                date: formatContactDateTime(NOW, "en-US"),
            }),
        );
        expect(positiveBorderWidths(screen.getByTestId("contact-details").props.style)).toEqual(
            [],
        );
        expect(positiveBorderWidths(screen.getByTestId("contact-hero").props.style)).toEqual([]);
        expect(positiveBorderWidths(screen.getByTestId("contact-about").props.style)).toEqual([]);

        await fireEvent.press(screen.getByTestId("contact-details-back"));
        expect(onBack).toHaveBeenCalledTimes(1);
    });

    it("hides empty fields, sections and the phone copy action", async () => {
        serverState.detail = makeDetail({
            name: " ",
            phone: null,
            origins: [],
            conversations: [],
            details: { version: 1, business: { email: "", website: [] } },
            avatar_version: null,
        });
        installServer();
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-detail-name")).toBeTruthy());
        expect(screen.queryByTestId("contact-detail-phone")).toBeNull();
        expect(screen.queryByTestId("contact-copy-phone")).toBeNull();
        expect(screen.queryByTestId("contact-about")).toBeNull();
        expect(screen.getByText(translate("contacts.noOrigins"))).toBeTruthy();
        expect(screen.getByText(translate("contacts.unnamed"))).toBeTruthy();
        expect(screen.getByTestId("contact-no-conversations")).toBeTruthy();
        expect(screen.getByTestId("contact-no-conversations").props.children).toBe(
            "No recent conversations.",
        );
        expect(mockAvatar).toHaveBeenCalledWith({
            orgId: ORG,
            contactId: CONTACT_ID,
            version: null,
        });
    });

    it("keeps only the filled fields inside About", async () => {
        serverState.detail = makeDetail({
            details: { version: 1, business: { email: "only@example.com" } },
        });
        installServer();
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-about")).toBeTruthy());
        expect(screen.getByTestId("contact-field-email").props.children).toBe(
            "only@example.com",
        );
        expect(screen.queryByTestId("contact-field-note")).toBeNull();
        expect(screen.queryByTestId("contact-field-description")).toBeNull();
        expect(screen.queryByTestId("contact-website-0")).toBeNull();
    });

    it("clears the previous identity and sheet when the next contact is inaccessible", async () => {
        installConversationServer();
        const view = await render(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
            { wrapper: ThemeProvider },
        );
        await fireEvent.press(await screen.findByTestId("contact-new-conversation"));
        await screen.findByTestId("active-contact-sheet");
        await view.rerender(
            <ContactDetailsScreen orgId={ORG} contactId="" onBack={jest.fn()} />,
        );
        expect(await screen.findByTestId("contact-details-error")).toBeTruthy();
        expect(screen.queryByText("Alice Novak")).toBeNull();
        expect(screen.queryByTestId("active-contact-sheet")).toBeNull();
    });

    it("shows a skeleton while loading and an error with retry", async () => {
        installServer();
        serverState.fail = true;
        configurePlatform({
            fetch: (input: string | URL | Request, init?: RequestInit) =>
                new Promise((resolve) => {
                    setTimeout(() => resolve(globalThis.fetch(input, init)), 40);
                }),
        } as never);
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        expect(screen.getByTestId("contact-details-loading")).toBeTruthy();
        expect(screen.getByTestId("contact-details-loading").props.accessibilityLabel).toBe(
            "Loading contact details…",
        );
        await waitFor(() => expect(screen.getByTestId("contact-details-error")).toBeTruthy());
        expect(screen.getByText("Could not load contact details.")).toBeTruthy();
        serverState.fail = false;
        await fireEvent.press(screen.getByTestId("contact-details-retry"));
        await waitFor(() => expect(screen.getByTestId("contact-detail-name")).toBeTruthy());
    });

    it("shows the error back action", async () => {
        installServer();
        serverState.fail = true;
        const onBack = jest.fn();
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={onBack} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-details-error")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contact-details-error-back"));
        expect(onBack).toHaveBeenCalledTimes(1);
    });

    it("returns to the list from the route and replaces it when there is no history", async () => {
        installServer();
        const view = await renderWithTheme(<ContactDetailsRoute />);
        await waitFor(() => expect(screen.getByTestId("contact-detail-name")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contact-details-back"));
        expect(mockBack).toHaveBeenCalledTimes(1);
        expect(mockReplace).not.toHaveBeenCalled();
        await view.unmount();

        mockRouter.canGoBack.mockReturnValue(false);
        await renderWithTheme(<ContactDetailsRoute />);
        await waitFor(() => expect(screen.getByTestId("contact-detail-name")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contact-details-back"));
        expect(mockReplace).toHaveBeenCalledWith(`/orgs/${ORG}/contacts`);
    });

    it("opens the new conversation sheet with the contact already selected and sends nothing", async () => {
        const server = installConversationServer();
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-new-conversation")).toBeTruthy());
        expect(screen.queryByTestId("active-contact-sheet")).toBeNull();
        expect(server.callsFor("POST", ACTIVE_CONTACT_PATH)).toHaveLength(0);

        await fireEvent.press(screen.getByTestId("contact-new-conversation"));
        expect(await screen.findByTestId("active-contact-sheet")).toBeTruthy();
        await waitFor(() =>
            expect(server.callsFor("POST", ACTIVE_CONTACT_CHECK_PATH)).toHaveLength(1),
        );
        expect(server.callsFor("POST", ACTIVE_CONTACT_CHECK_PATH)[0]?.body).toEqual({
            target: { kind: "contact", id: CONTACT_ID },
            integration_id: null,
            destination: { kind: "personal" },
        });
        expect(openCalls(server)).toHaveLength(0);
        expect(await screen.findByTestId("active-contact-primary")).toBeTruthy();
    });

    it("opens the personal conversation with replace so back returns to the contacts list", async () => {
        const server = installConversationServer({
            conversationId: "cv_personal",
            personal: true,
        });
        const view = await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-new-conversation")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contact-new-conversation"));
        await screen.findByTestId("active-contact-sheet");
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
                disabled: false,
            }),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));

        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith(
                `/orgs/${ORG}/internal/line/cv_personal`,
            ),
        );
        expect(openCalls(server)).toHaveLength(1);
        await waitFor(() => expect(screen.queryByTestId("active-contact-sheet")).toBeNull());
        expect(screen.getByTestId("contact-detail-name")).toBeTruthy();
        await view.unmount();
    });

    it("keeps the company conversation route when the opened conversation is not personal", async () => {
        installConversationServer({ conversationId: "cv_company", personal: false });
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-new-conversation")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contact-new-conversation"));
        await screen.findByTestId("active-contact-sheet");
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-primary").props.accessibilityState).toMatchObject({
                disabled: false,
            }),
        );
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith(`/orgs/${ORG}/inbox/cv_company`),
        );
    });

    it("shows only colleagues when the server has no active contact capability", async () => {
        const server = installConversationServer({ activeContact: false });
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-new-conversation")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("contact-new-conversation"));
        const sheet = await screen.findByTestId("active-contact-sheet");
        expect(sheet).toBeTruthy();
        await waitFor(() =>
            expect(screen.getByTestId("active-contact-picker-person-user:lia")).toBeTruthy(),
        );
        expect(screen.queryByTestId("active-contact-picker-new-number")).toBeNull();
        expect(screen.queryByTestId("active-contact-picker-group-org")).toBeNull();
        expect(server.callsFor("POST", ACTIVE_CONTACT_CHECK_PATH)).toHaveLength(0);
        expect(server.callsFor("POST", ACTIVE_CONTACT_PATH)).toHaveLength(0);

        await fireEvent.press(screen.getByTestId("active-contact-picker-person-user:lia"));
        await fireEvent.press(screen.getByTestId("active-contact-primary"));
        await waitFor(() =>
            expect(mockReplace).toHaveBeenCalledWith(`/orgs/${ORG}/internal/cv_internal`),
        );
        expect(server.callsFor("POST", INTERNAL_CONVERSATIONS_PATH)[0]?.body).toEqual({
            participant_ids: ["user:lia"],
        });
    });

    it("hides the new conversation action from readers", async () => {
        mockSessionState.canWrite = false;
        installConversationServer();
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-detail-name")).toBeTruthy());
        expect(screen.queryByTestId("contact-new-conversation")).toBeNull();
    });

    it("shows the Portuguese texts from the catalog", async () => {
        setLocale("pt-BR");
        installServer();
        await renderWithTheme(
            <ContactDetailsScreen orgId={ORG} contactId={CONTACT_ID} onBack={jest.fn()} />,
        );
        await waitFor(() => expect(screen.getByTestId("contact-about")).toBeTruthy());
        expect(screen.getByText(translate("contacts.information"))).toBeTruthy();
        expect(screen.getByText(translate("contacts.origins"))).toBeTruthy();
        expect(screen.getByText(translate("contacts.recentConversations"))).toBeTruthy();
        expect(screen.getByTestId("contact-updated-at").props.children).toBe(
            translate("contacts.updatedAt", {
                date: formatContactDateTime(NOW, "pt-BR"),
            }),
        );
    });
});
