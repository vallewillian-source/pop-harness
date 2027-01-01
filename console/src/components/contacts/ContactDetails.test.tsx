import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { ComponentProps } from "react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ContactDetail } from "../../api/contacts";
import { formatContactDateTime, formatContactPhone } from "../../contacts/contactFormat";
import { setLocale } from "../../i18n";
import { contacts as enUSContacts } from "../../i18n/en-US/contacts";
import { activeContact as enUSActiveContact } from "../../i18n/en-US/activeContact";
import { contacts as ptBRContacts } from "../../i18n/pt-BR/contacts";
import { apiError, FakeServer } from "../../testing/server";
import { ContactDetails } from "./ContactDetails";

const ORG = "org_1";
const CONTACT_ID = "ct_1";
const DETAIL_PATH = "/admin/v1/orgs/org_1/contacts/ct_1";
const REFRESH_PATH = "/admin/v1/orgs/org_1/contacts/ct_1/refresh";
const CHANNELS_PATH = "/admin/v1/orgs/org_1/contacts/ct_1/channels";
const CONVERSATIONS_PATH = "/admin/v1/orgs/org_1/contacts/ct_1/conversations";

const FIRST_AT = 1764000000000;
const LAST_AT = 1764086400000;
const UPDATED_AT = 1764090000000;

function baseDetail(overrides: Partial<ContactDetail> = {}): ContactDetail {
    return {
        id: CONTACT_ID,
        name: "Alice Novak",
        letter: "A",
        phone: "5511912345678",
        avatar_version: null,
        integration_id: null,
        origins: [
            {
                integration_id: "int_1",
                label: "Store Main",
                kind: "whatsapp",
                name: "Alice Store",
                first_contact_at: FIRST_AT,
                last_contact_at: LAST_AT,
            },
        ],
        first_contact_at: FIRST_AT,
        last_contact_at: LAST_AT,
        updated_at: UPDATED_AT,
        details: {
            version: 1,
            about: "Replies from Monday to Friday",
            business: {
                email: "alice@example.com",
                website: ["https://example.com/store"],
                description: "Fictional shop",
            },
        },
        details_at: FIRST_AT,
        conversations: [
            {
                id: "cv_1",
                channel: "whatsapp",
                integration_id: "int_1",
                status: "open",
                last_message_at: LAST_AT,
                created_at: FIRST_AT,
            },
        ],
        ...overrides,
    };
}

function deferred<T>() {
    let resolve!: (value: T) => void;
    let reject!: (reason?: unknown) => void;
    const promise = new Promise<T>((res, rej) => {
        resolve = res;
        reject = rej;
    });
    return { promise, resolve, reject };
}

function installRefreshGate(): { gate: ReturnType<typeof deferred<void>>; fetchMock: ReturnType<typeof vi.fn> } {
    const baseFetch = globalThis.fetch;
    const gate = deferred<void>();
    const fetchMock = vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
        const url = typeof input === "string" ? input : input instanceof URL ? input.toString() : input.url;
        const method = (init?.method ?? "GET").toUpperCase();
        if (method === "POST" && url.includes("/refresh")) await gate.promise;
        return baseFetch(input, init);
    });
    vi.stubGlobal("fetch", fetchMock);
    return { gate, fetchMock };
}

function renderDetails(props: Partial<ComponentProps<typeof ContactDetails>> = {}) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
            <ContactDetails orgId={ORG} contactId={CONTACT_ID} canWrite {...props} />
        </MemoryRouter>,
    );
}

afterEach(() => {
    vi.unstubAllGlobals();
    Reflect.deleteProperty(navigator, "clipboard");
});

describe("ContactDetails", () => {
    it("shows the stored detail first, refreshes it afterwards and keeps the top mounted", async () => {
        const stored = baseDetail();
        const refreshed = baseDetail({
            phone: "5511999998888",
            details: {
                version: 1,
                about: "Updated note",
                business: {
                    email: "updated@example.com",
                    website: ["https://example.com/updated"],
                    description: "Updated description",
                },
            },
            details_at: UPDATED_AT + 1000,
            updated_at: UPDATED_AT + 1000,
        });
        const server = new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: stored })
            .respond("POST", REFRESH_PATH, { status: 200, body: refreshed })
            .install();
        const { gate, fetchMock } = installRefreshGate();

        const { container } = renderDetails();
        expect(container.querySelector("[data-state='loading']")).not.toBeNull();
        expect(screen.getByText(enUSContacts.loadingDetails)).toBeInTheDocument();

        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(screen.getByText("Replies from Monday to Friday")).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.fieldDescription)).toBeInTheDocument();
        await waitFor(() =>
            expect(
                fetchMock.mock.calls.some(
                    ([input, init]) =>
                        String(input).includes("/refresh") &&
                        (init as RequestInit | undefined)?.method === "POST",
                ),
            ).toBe(true),
        );
        const top = container.querySelector(".poph-contact-details__top");
        expect(top).not.toBeNull();

        await act(async () => {
            gate.resolve();
        });

        expect(await screen.findByText("Updated note")).toBeInTheDocument();
        expect(screen.getByText(formatContactPhone("5511999998888"))).toBeInTheDocument();
        expect(screen.queryByText("Replies from Monday to Friday")).toBeNull();
        expect(container.querySelector(".poph-contact-details__top")).toBe(top);
        expect(server.callsFor("GET", DETAIL_PATH)).toHaveLength(1);
        expect(server.callsFor("POST", REFRESH_PATH)).toHaveLength(1);
        expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
    });

    it("renders the about fields, hides empty ones and links only http and https in another tab", async () => {
        const detail = baseDetail({
            details: {
                version: 1,
                about: "See https://notes.example.com/page. Ignore javascript:alert('x') and ftp://files.example.com",
                business: {
                    email: "alice@example.com",
                    website: ["https://example.com/store", "javascript:alert(1)", "example.com"],
                    description: "Fictional shop",
                },
            },
            conversations: [],
        });
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails();

        expect(await screen.findByText("Fictional shop")).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: enUSContacts.information })).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.fieldNote)).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.fieldEmail)).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.fieldWebsite)).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.fieldDescription)).toBeInTheDocument();

        const links = screen.getAllByRole("link");
        expect(links.map((link) => link.getAttribute("href")).sort()).toEqual([
            "https://example.com/store",
            "https://notes.example.com/page",
        ]);
        for (const link of links) {
            expect(link).toHaveAttribute("target", "_blank");
            expect(link).toHaveAttribute("rel", "noopener noreferrer");
        }
        expect(screen.queryByRole("link", { name: /javascript:/i })).toBeNull();
        expect(screen.queryByRole("link", { name: /ftp:/i })).toBeNull();
        expect(screen.queryByRole("link", { name: /alice@example\.com/ })).toBeNull();
        expect(screen.getByText("alice@example.com").closest("a")).toBeNull();
        expect(screen.getByText("example.com").closest("a")).toBeNull();
        expect(screen.getByText(enUSContacts.noConversations)).toBeInTheDocument();
    });

    it("shows fallbacks for missing names and origins without empty information fields", async () => {
        const detail = baseDetail({
            name: "  ",
            phone: null,
            origins: [],
            conversations: [],
            details: {
                version: 1,
                about: "   ",
                business: { email: "", website: [], description: "  " },
            },
        });
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails();

        expect(await screen.findByRole("heading", { name: enUSContacts.unnamed })).toBeInTheDocument();
        expect(screen.queryByRole("heading", { name: enUSContacts.information })).toBeNull();
        expect(screen.queryByText(enUSContacts.fieldNote)).toBeNull();
        expect(screen.queryByText(enUSContacts.fieldEmail)).toBeNull();
        expect(screen.queryByText(enUSContacts.fieldWebsite)).toBeNull();
        expect(screen.queryByText(enUSContacts.fieldDescription)).toBeNull();
        expect(screen.getByText(enUSContacts.noOrigins)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: enUSContacts.copyPhone })).toBeNull();
        expect(screen.getByText(enUSContacts.noConversations)).toBeInTheDocument();
    });

    it("shows only the non-empty about field when another field is empty", async () => {
        const detail = baseDetail({
            details: { version: 1, about: "Only the note is set" },
            conversations: [],
        });
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails();

        expect(await screen.findByText("Only the note is set")).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.fieldNote)).toBeInTheDocument();
        expect(screen.queryByText(enUSContacts.fieldEmail)).toBeNull();
        expect(screen.queryByText(enUSContacts.fieldWebsite)).toBeNull();
        expect(screen.queryByText(enUSContacts.fieldDescription)).toBeNull();
    });

    it("copies the phone to the clipboard and shows the copied state", async () => {
        const user = userEvent.setup();
        const writeText = vi.fn().mockResolvedValue(undefined);
        Object.defineProperty(navigator, "clipboard", { value: { writeText }, configurable: true });
        const detail = baseDetail();
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails();

        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: enUSContacts.copyPhone }));
        expect(writeText).toHaveBeenCalledWith("5511912345678");
        expect(
            await screen.findByRole("button", { name: enUSContacts.copied }),
        ).toBeInTheDocument();
    });

    it("shows the not found state when the contact is hidden or gone", async () => {
        const user = userEvent.setup();
        const onBack = vi.fn();
        new FakeServer().respond("GET", DETAIL_PATH, apiError(404, "not_found", "contact not found")).install();
        renderDetails({ onBack });

        expect(await screen.findByText(enUSContacts.notFoundTitle)).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.notFoundDescription)).toBeInTheDocument();
        expect(screen.queryByText("Alice Novak")).toBeNull();
        await user.click(screen.getByRole("button", { name: enUSContacts.back }));
        expect(onBack).toHaveBeenCalledTimes(1);
    });

    it("turns into the not found state when the refresh answers 404", async () => {
        const stored = baseDetail();
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: stored })
            .respond("POST", REFRESH_PATH, apiError(404, "not_found", "contact not found"))
            .install();
        renderDetails();
        expect(await screen.findByText(enUSContacts.notFoundTitle)).toBeInTheDocument();
    });

    it("shows the load error and retries", async () => {
        const user = userEvent.setup();
        let attempts = 0;
        const detail = baseDetail();
        new FakeServer()
            .respond("GET", DETAIL_PATH, () => {
                attempts += 1;
                if (attempts === 1) return apiError(500, "internal", "could not load the contact");
                return { status: 200, body: detail };
            })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails();

        expect(await screen.findByText(enUSContacts.detailsError)).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.detailsError).closest("[role='alert']")).not.toBeNull();
        await user.click(screen.getByRole("button", { name: enUSContacts.retry }));
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(attempts).toBe(2);
    });

    it("keeps the stored detail when the refresh fails softly", async () => {
        const stored = baseDetail();
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: stored })
            .respond("POST", REFRESH_PATH, apiError(500, "internal", "profile refresh failed"))
            .install();
        renderDetails();

        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        await waitFor(() => {
            expect(screen.getByText("Alice Novak")).toBeInTheDocument();
        });
        expect(screen.getByText("Replies from Monday to Friday")).toBeInTheDocument();
        expect(screen.queryByText(enUSContacts.detailsError)).toBeNull();
    });

    it("renders all visible origins with decorative icons and a neutral fallback", async () => {
        const detail = baseDetail();
        detail.origins.push({
            ...detail.origins[0]!,
            integration_id: null,
            kind: "unknown",
            label: "Support",
            name: "",
        });
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails();

        const section = await screen.findByRole("region", { name: enUSContacts.origins });
        for (const label of ["WhatsApp · Store Main", "Channel · Support"]) {
            expect(within(section).getByText(label).querySelector("svg")).toHaveAttribute("aria-hidden", "true");
        }
        expect(within(section).getAllByText(/Name used/)).toHaveLength(1);
        expect(screen.getByRole("link", { name: /Open conversation on WhatsApp · Store Main/ })).toBeVisible();
    });

    it("lists channels and at most five recent conversations with their links", async () => {
        const detail = baseDetail({
            conversations: Array.from({ length: 6 }, (_, index) => ({
                id: `cv_${index + 1}`,
                channel: "whatsapp",
                integration_id: "int_1",
                status: "open",
                last_message_at: LAST_AT - index * 1000,
                created_at: FIRST_AT,
            })),
        });
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails();

        expect(await screen.findByText("Alice Store")).toBeInTheDocument();
        const channelsSection = screen
            .getByRole("heading", { name: enUSContacts.origins })
            .closest("section") as HTMLElement;
        expect(within(channelsSection).getByText("WhatsApp · Store Main")).toBeInTheDocument();
        expect(within(channelsSection).getByText("Alice Store")).toBeInTheDocument();
        expect(
            within(channelsSection).getByText(new RegExp(enUSContacts.usedName)),
        ).toBeInTheDocument();
        expect(within(channelsSection).getByText(enUSContacts.firstContact)).toBeInTheDocument();
        expect(within(channelsSection).getByText(enUSContacts.lastContact)).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: enUSContacts.recentConversations })).toBeInTheDocument();
        const conversationsSection = screen
            .getByRole("heading", { name: enUSContacts.recentConversations })
            .closest("section") as HTMLElement;
        const links = within(conversationsSection).getAllByRole("link");
        expect(links).toHaveLength(5);
        expect(links[0]).toHaveAttribute("href", "/orgs/org_1/inbox/cv_1");
        expect(links[4]).toHaveAttribute("href", "/orgs/org_1/inbox/cv_5");
        expect(within(conversationsSection).getAllByText(enUSContacts.conversationStatusOpen)).toHaveLength(5);
    });

    it("opens the new conversation modal with the contact preselected and returns focus on Escape", async () => {
        const user = userEvent.setup();
        const detail = baseDetail();
        const checkCalls: unknown[] = [];
        const server = new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .respond("GET", "/admin/v1/orgs/org_1/active-contact/targets", {
                status: 200,
                body: { sections: [] },
            })
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("GET", "/admin/v1/orgs/org_1/departments", {
                status: 200,
                body: { items: [], next_cursor: null },
            })
            .respond("POST", "/admin/v1/orgs/org_1/active-contact/check", (call) => {
                checkCalls.push(call.body);
                return {
                    status: 200,
                    body: {
                        contact: {
                            name: "Alice Novak",
                            phone: "+55 11 91234-5678",
                            avatar_url: null,
                        },
                        channels: [
                            {
                                integration_id: "int_1",
                                label: "Store Main",
                                personal_line: false,
                                selected: true,
                            },
                        ],
                        existing: null,
                        assistant: null,
                        suggested: "create",
                    },
                };
            })
            .install();
        renderDetails();

        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        const trigger = screen.getByRole("button", { name: enUSContacts.newConversation });
        await user.click(trigger);
        const dialog = await screen.findByRole("dialog", {
            name: enUSActiveContact.title,
        });
        expect(await within(dialog).findByRole("button", { name: enUSActiveContact.change })).toBeInTheDocument();
        expect(checkCalls).toHaveLength(1);
        expect(checkCalls[0]).toMatchObject({
            target: { kind: "contact", id: CONTACT_ID },
        });
        expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
        expect(server.callsFor("GET", CHANNELS_PATH)).toHaveLength(0);

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(trigger).toHaveFocus();
        expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
    });

    it("hides the new conversation action from a reader", async () => {
        const detail = baseDetail();
        new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        renderDetails({ canWrite: false });

        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        expect(
            screen.queryByRole("button", { name: enUSContacts.newConversation }),
        ).toBeNull();
    });

    it("renders the details labels in English and Brazilian Portuguese", async () => {
        const detail = baseDetail();
        const handler = () =>
            new FakeServer()
                .respond("GET", DETAIL_PATH, { status: 200, body: detail })
                .respond("POST", REFRESH_PATH, { status: 200, body: detail })
                .install();

        handler();
        const english = renderDetails();
        expect(await screen.findByRole("heading", { name: enUSContacts.information })).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: enUSContacts.origins })).toBeInTheDocument();
        expect(
            screen.getByRole("heading", { name: enUSContacts.recentConversations }),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: enUSContacts.newConversation })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: enUSContacts.copyPhone })).toBeInTheDocument();
        expect(
            screen.getByText(
                enUSContacts.updatedAt.replace(
                    "{date}",
                    formatContactDateTime(detail.updated_at, "en-US"),
                ),
            ),
        ).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.fieldNote)).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.usedName, { exact: false })).toBeInTheDocument();
        english.unmount();
        vi.unstubAllGlobals();

        act(() => setLocale("pt-BR"));
        handler();
        renderDetails();
        expect(
            await screen.findByRole("heading", { name: ptBRContacts.information }),
        ).toBeInTheDocument();
        expect(screen.getByRole("heading", { name: ptBRContacts.origins })).toBeInTheDocument();
        expect(
            screen.getByRole("heading", { name: ptBRContacts.recentConversations }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: ptBRContacts.newConversation }),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: ptBRContacts.copyPhone })).toBeInTheDocument();
        expect(
            screen.getByText(
                ptBRContacts.updatedAt.replace(
                    "{date}",
                    formatContactDateTime(detail.updated_at, "pt-BR"),
                ),
            ),
        ).toBeInTheDocument();
        expect(screen.getByText(ptBRContacts.fieldDescription)).toBeInTheDocument();
    });

    it("does not send when a conversation link is clicked and keeps the status label", async () => {
        const detail = baseDetail();
        const server = new FakeServer()
            .respond("GET", DETAIL_PATH, { status: 200, body: detail })
            .respond("POST", REFRESH_PATH, { status: 200, body: detail })
            .install();
        function Probe() {
            const location = useLocation();
            return <output data-testid="location">{location.pathname}</output>;
        }
        const { container } = render(
            <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
                <ContactDetails orgId={ORG} contactId={CONTACT_ID} />
                <Probe />
            </MemoryRouter>,
        );
        const link = await screen.findByRole("link", { name: /In progress/ });
        expect(link).toHaveAttribute("href", "/orgs/org_1/inbox/cv_1");
        fireEvent.click(link);
        await waitFor(() =>
            expect(screen.getByTestId("location")).toHaveTextContent("/orgs/org_1/inbox/cv_1"),
        );
        expect(server.callsFor("POST", CONVERSATIONS_PATH)).toHaveLength(0);
        expect(container.querySelector(".poph-contact-details")).not.toBeNull();
    });
});
