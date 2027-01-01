import { useState } from "react";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation, type Location } from "react-router-dom";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type {
    ActiveContactCheckResult,
    ActiveContactExisting,
    ActiveContactSection,
} from "../../../api/activeContact";
import type { InternalConversation } from "../../../api/internalChat";
import { activeContact as copy } from "../../../i18n/en-US/activeContact";
import { activeContact as ptCopy } from "../../../i18n/pt-BR/activeContact";
import { clearPeopleCache } from "../../../hooks/usePeople";
import { apiError, FakeServer } from "../../../testing/server";
import { waitForModalFocus } from "../../../testing/modal";
import type { ActiveContactInitialContact } from "./ActiveContactModal";
import { ActiveContactModal } from "./ActiveContactModal";

const ORG = "org_1";
const TARGETS_PATH = `/admin/v1/orgs/${ORG}/active-contact/targets`;
const CHECK_PATH = `/admin/v1/orgs/${ORG}/active-contact/check`;
const OPEN_PATH = `/admin/v1/orgs/${ORG}/active-contact`;
const MEMBERS_PATH = `/admin/v1/orgs/${ORG}/members`;
const DEPARTMENTS_PATH = `/admin/v1/orgs/${ORG}/departments`;

type ApiResponse = { status: number; body?: unknown; text?: string };

type ServerOptions = {
    targets?: ActiveContactSection[];
    check?: (body: unknown) => ApiResponse;
    open?: (body: unknown) => ApiResponse;
    internal?: () => ApiResponse;
    members?: () => ApiResponse;
    departments?: () => ApiResponse;
};

function teamSection(): ActiveContactSection {
    return {
        source: "org",
        label: "Company contacts",
        items: [
            {
                target: { kind: "contact", id: "ct_juliana" },
                name: "Juliana Prado",
                phone: "+55 11 98765-4321",
                avatar_url: null,
                origins: [{ kind: "whatsapp", label: "WhatsApp" }],
            },
            {
                target: { kind: "contact", id: "ct_carlos" },
                name: "Carlos Menezes",
                phone: "+55 21 99876-5432",
                avatar_url: null,
                origins: [],
            },
        ],
        next_cursor: null,
    };
}

function channelSection(): ActiveContactSection {
    return {
        source: "int_wa",
        label: "WhatsApp",
        items: [
            {
                target: { kind: "channel_contact", id: "cc_ana" },
                name: "Ana Beatriz",
                phone: "+55 11 91234-5678",
                avatar_url: null,
                origins: [{ kind: "whatsapp", label: "WhatsApp" }],
            },
            {
                target: { kind: "channel_contact", id: "cc_dup" },
                name: "Juliana Prado",
                phone: "+55 11 98765-4321",
                avatar_url: null,
                origins: [{ kind: "whatsapp", label: "WhatsApp" }],
            },
        ],
        next_cursor: null,
    };
}

function membersResponse(): ApiResponse {
    return {
        status: 200,
        body: {
            items: [
                {
                    department_id: "dep_sales",
                    actor_ids: ["user:leo", "user:bia"],
                    actors: [
                        { actor_id: "user:leo", display_name: "Leo Mendes" },
                        { actor_id: "user:bia", display_name: "Bia Costa" },
                    ],
                },
            ],
            next_cursor: null,
        },
    };
}

function departmentsResponse(): ApiResponse {
    return {
        status: 200,
        body: {
            items: [
                {
                    id: "dep_sales",
                    name: "Sales",
                    status: "active",
                    description: "",
                    org_id: ORG,
                    created_at: 1,
                    updated_at: 1,
                    version: 1,
                },
                {
                    id: "dep_support",
                    name: "Support",
                    status: "active",
                    description: "",
                    org_id: ORG,
                    created_at: 1,
                    updated_at: 1,
                    version: 1,
                },
            ],
            next_cursor: null,
        },
    };
}

function preview(overrides: Partial<ActiveContactCheckResult> = {}): ActiveContactCheckResult {
    return {
        contact: { name: "Juliana Prado", phone: "+55 11 98765-4321", avatar_url: null },
        channels: [
            {
                integration_id: "int_1",
                label: "Company line",
                personal_line: false,
                selected: true,
            },
        ],
        existing: null,
        assistant: null,
        suggested: "create",
        ...overrides,
    };
}

function existingConversation(
    overrides: Partial<ActiveContactExisting> = {},
): ActiveContactExisting {
    return {
        conversation_id: "conv_existing",
        scope: "company",
        version: 7,
        status: "transferred",
        department: { id: "dep_sales", name: "Sales" },
        attended_by: null,
        ...overrides,
    };
}

function openedResponse(overrides: Partial<{ conversation_id: string; outcome: string; personal: boolean }> = {}): ApiResponse {
    return {
        status: 201,
        body: {
            conversation_id: "conv_new",
            outcome: "created",
            personal: false,
            ...overrides,
        },
    };
}

function internalConversation(): InternalConversation {
    return { id: "conv_internal" } as InternalConversation;
}

function installServer(options: ServerOptions = {}): FakeServer {
    const server = new FakeServer();
    server.respond("GET", MEMBERS_PATH, options.members ?? membersResponse);
    server.respond("GET", DEPARTMENTS_PATH, options.departments ?? departmentsResponse);
    server.respond("GET", TARGETS_PATH, {
        status: 200,
        body: { sections: options.targets ?? [teamSection(), channelSection()] },
    });
    server.respond("POST", CHECK_PATH, (call) =>
        options.check !== undefined
            ? options.check(call.body)
            : { status: 200, body: preview() },
    );
    server.respond("POST", OPEN_PATH, (call) =>
        options.open !== undefined ? options.open(call.body) : openedResponse(),
    );
    server.respond("POST", "/internal-conversations", options.internal ?? {
        status: 201,
        body: internalConversation(),
    });
    return server.install();
}

function openCalls(server: FakeServer) {
    return server.calls.filter(
        (call) => call.method === "POST" && call.url.endsWith(`/${ORG}/active-contact`),
    );
}

function checkCalls(server: FakeServer) {
    return server.callsFor("POST", "/active-contact/check");
}

function assertNoMessageSent(server: FakeServer) {
    for (const call of server.calls) {
        if (call.method === "GET") continue;
        if (call.url.includes("/internal-conversations")) continue;
        expect(call.url).not.toContain("/messages");
        expect(call.url).not.toContain("/contacts/");
        expect(call.url).not.toContain("/conversations");
    }
}

function LocationProbe() {
    const location: Location = useLocation();
    return (
        <output data-testid="location" data-state={JSON.stringify(location.state)}>
            {location.pathname}
        </output>
    );
}

type HarnessProps = {
    initialContact?: ActiveContactInitialContact | null;
    onOpened?: Parameters<typeof ActiveContactModal>[0]["onOpened"];
    canConfigureChannels?: boolean;
    onOpenChannels?: () => void;
    currentActorId?: string | null;
};

function Harness({
    initialContact = null,
    onOpened,
    canConfigureChannels = true,
    onOpenChannels,
    currentActorId = null,
}: HarnessProps) {
    const [open, setOpen] = useState(false);
    return (
        <>
            <button type="button" onClick={() => setOpen(true)}>
                Open modal
            </button>
            <ActiveContactModal
                orgId={ORG}
                open={open}
                onOpenChange={setOpen}
                onOpened={onOpened}
                initialContact={initialContact}
                canConfigureChannels={canConfigureChannels}
                onOpenChannels={onOpenChannels}
                currentActorId={currentActorId}
                searchDebounceMs={0}
            />
            <LocationProbe />
        </>
    );
}

function renderModal(props: HarnessProps = {}) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
            <Harness {...props} />
        </MemoryRouter>,
    );
}

async function openModal(user: ReturnType<typeof userEvent.setup>) {
    await user.click(screen.getByRole("button", { name: "Open modal" }));
    const dialog = await screen.findByRole("dialog", { name: copy.title });
    await waitForModalFocus();
    return dialog;
}


async function openPicker(user: ReturnType<typeof userEvent.setup>) {
    const dialog = await openModal(user);
    await user.click(within(dialog).getByRole("combobox", { name: copy.fieldTarget }));
    await screen.findByRole("option", { name: /Juliana Prado/ });
    return dialog;
}

beforeEach(() => {
    clearPeopleCache();
});

afterEach(() => {
    clearPeopleCache();
    vi.unstubAllGlobals();
});

describe("ActiveContactModal picker and form", () => {
    it("groups colleagues, company contacts and channels and does not repeat the same person", async () => {
        const user = userEvent.setup();
        installServer();
        renderModal();
        const dialog = await openModal(user);

        await user.click(within(dialog).getByRole("combobox", { name: copy.fieldTarget }));
        await screen.findByRole("option", { name: /Juliana Prado/ });

        expect(screen.getByRole("group", { name: copy.sectionTeam })).toBeInTheDocument();
        expect(screen.getByRole("group", { name: copy.sectionOrgContacts })).toBeInTheDocument();
        expect(screen.getByRole("group", { name: "WhatsApp" })).toBeInTheDocument();
        expect(screen.getAllByRole("option", { name: /Juliana Prado/ })).toHaveLength(1);
        expect(screen.getByRole("option", { name: /Leo Mendes/ })).toBeInTheDocument();
        expect(screen.getByRole("option", { name: /Ana Beatriz/ })).toBeInTheDocument();
        expect(screen.getByRole("option", { name: /Use a new number/ })).toBeInTheDocument();
        expect(within(dialog).getByRole("button", { name: copy.open })).toBeDisabled();
        expect(within(dialog).getByText(copy.targetHint)).toBeInTheDocument();
    });

    it("selects a contact, checks it and opens the conversation without sending a message", async () => {
        const user = userEvent.setup();
        const onOpened = vi.fn();
        const server = installServer();
        renderModal({ onOpened });
        await openPicker(user);

        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));
        expect(await screen.findByRole("button", { name: copy.change })).toBeInTheDocument();
        const dialog = screen.getByRole("dialog", { name: copy.title });
        expect(within(dialog).getByRole("radio", { name: new RegExp(copy.destinationPersonal) })).toBeChecked();
        expect(within(dialog).getByRole("combobox", { name: copy.fieldLine })).toHaveValue("int_1");

        await user.click(within(dialog).getByRole("button", { name: copy.open }));

        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_new`),
        );
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(onOpened).toHaveBeenCalledWith({
            kind: "conversation",
            conversationId: "conv_new",
            outcome: "created",
            personal: false,
        });
        expect(screen.getByTestId("location")).toHaveAttribute(
            "data-state",
            JSON.stringify({ focusComposer: true }),
        );
        expect(checkCalls(server)).toHaveLength(1);
        expect(openCalls(server)).toHaveLength(1);
        expect(openCalls(server)[0]?.body).toEqual({
            target: { kind: "contact", id: "ct_juliana" },
            integration_id: "int_1",
            destination: { kind: "personal" },
            existing: "reopen",
            with_assistant: false,
        });
        assertNoMessageSent(server);
    });

    it("opens a new number through the mask, checks it and creates once on a double click", async () => {
        const user = userEvent.setup();
        const server = installServer();
        renderModal();
        await openPicker(user);

        await user.click(screen.getByRole("option", { name: /Use a new number/ }));
        const phone = await screen.findByLabelText(copy.fieldPhone);
        await user.type(phone, "11912345678");
        expect(phone).toHaveValue("(11) 91234-5678");
        expect(checkCalls(server)).toHaveLength(0);

        const dialog = screen.getByRole("dialog", { name: copy.title });
        const openButton = within(dialog).getByRole("button", { name: copy.open });
        fireEvent.click(openButton);
        fireEvent.click(openButton);

        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_new`),
        );
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(checkCalls(server)).toHaveLength(1);
        expect(openCalls(server)).toHaveLength(1);
        expect(openCalls(server)[0]?.body).toMatchObject({
            target: { kind: "phone", phone: "+5511912345678" },
            integration_id: "int_1",
            destination: { kind: "personal" },
        });
        assertNoMessageSent(server);
    });

    it("shows the incomplete field error without checking WhatsApp", async () => {
        const user = userEvent.setup();
        const server = installServer();
        renderModal();
        await openPicker(user);

        await user.click(screen.getByRole("option", { name: /Use a new number/ }));
        const phone = await screen.findByLabelText(copy.fieldPhone);
        await user.type(phone, "119123");
        await user.click(screen.getByRole("button", { name: copy.open }));

        const alert = await screen.findByRole("alert");
        expect(alert).toHaveTextContent(copy.errorIncomplete);
        expect(phone).toHaveAttribute("aria-invalid", "true");
        expect(phone).toHaveAttribute("aria-describedby");
        expect(checkCalls(server)).toHaveLength(0);
        expect(openCalls(server)).toHaveLength(0);
        expect(screen.getByRole("dialog", { name: copy.title })).toBeInTheDocument();
    });

    it("shows a department with an assistant, its explainer and submits the department", async () => {
        const user = userEvent.setup();
        const server = installServer({
            check: () =>
                ({
                    status: 200,
                    body: preview({ assistant: { agent_id: "agt_1", name: "Bia Assistant" } }),
                }),
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));
        await screen.findByRole("button", { name: copy.change });

        const dialog = screen.getByRole("dialog", { name: copy.title });
        const departmentRadio = within(dialog).getByRole("radio", {
            name: new RegExp(copy.destinationDepartment),
        });
        await user.click(departmentRadio);
        const assistantSwitch = await within(dialog).findByRole("switch", {
            name: /Bia Assistant/,
        });
        expect(assistantSwitch).not.toBeChecked();
        await user.click(assistantSwitch);
        expect(assistantSwitch).toBeChecked();

        await user.click(within(dialog).getByRole("button", { name: copy.open }));
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_new`),
        );
        expect(openCalls(server)[0]?.body).toMatchObject({
            destination: { kind: "department", department_id: "dep_sales" },
            with_assistant: true,
        });
    });

    it("explains the destination with the shared-line notice on the company line", async () => {
        const user = userEvent.setup();
        installServer();
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));
        await screen.findByRole("button", { name: copy.change });

        const trigger = screen.getByRole("button", { name: copy["infoDestination.aria"] });
        await user.click(trigger);
        const tooltip = await screen.findByRole("tooltip");
        expect(tooltip).toHaveTextContent(copy.infoDestination);
        expect(tooltip).toHaveTextContent(copy.infoDestinationShared);
    });
});

describe("ActiveContactModal colleague and existing conversation", () => {
    it("opens the internal chat with a colleague without calling the active contact routes", async () => {
        const user = userEvent.setup();
        const server = installServer();
        renderModal();
        await openPicker(user);

        await user.click(screen.getByRole("option", { name: /Leo Mendes/ }));
        expect(await screen.findByText(copy.colleagueBody.replace("{name}", "Leo Mendes"))).toBeInTheDocument();
        const dialog = screen.getByRole("dialog", { name: copy.title });
        expect(within(dialog).queryByLabelText(copy.fieldPhone)).toBeNull();
        expect(within(dialog).queryByRole("radiogroup")).toBeNull();

        await user.click(within(dialog).getByRole("button", { name: copy.colleagueOpen }));
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(
                `/orgs/${ORG}/inbox/internal/conv_internal`,
            ),
        );
        expect(checkCalls(server)).toHaveLength(0);
        expect(openCalls(server)).toHaveLength(0);
        expect(server.callsFor("POST", "/internal-conversations")).toHaveLength(1);
        assertNoMessageSent(server);
    });

    it("offers reopen and take over by default and opens a separate personal conversation", async () => {
        const user = userEvent.setup();
        const server = installServer({
            check: () =>
                ({
                    status: 200,
                    body: preview({ existing: existingConversation(), suggested: "reopen" }),
                }),
            open: () =>
                openedResponse({ conversation_id: "conv_new", outcome: "created", personal: true }),
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));

        const reopen = await screen.findByRole("button", {
            name: copy.reopenAndTakeover.replace("{department}", "Sales"),
        });
        const separate = screen.getByRole("button", { name: copy.separate });
        expect(separate).toBeInTheDocument();
        expect(screen.getByText(copy.separateHint)).toBeInTheDocument();
        expect(screen.getByText("Sales")).toBeInTheDocument();
        expect(screen.getByText(copy.statusOpen)).toBeInTheDocument();
        expect(reopen).toBeInTheDocument();

        await user.click(separate);
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(
                `/orgs/${ORG}/inbox/internal/line/conv_new`,
            ),
        );
        expect(openCalls(server)[0]?.body).toMatchObject({
            existing: "separate",
            destination: { kind: "personal" },
        });
        expect(openCalls(server)[0]?.body).not.toHaveProperty("expected_version");
    });

    it("asks for confirmation when taking over from a colleague or an assistant", async () => {
        const user = userEvent.setup();
        const server = installServer({
            check: () =>
                ({
                    status: 200,
                    body: preview({
                        existing: existingConversation({
                            attended_by: { kind: "human", name: "Bruno Silva" },
                        }),
                        suggested: "reopen",
                    }),
                }),
            open: () =>
                openedResponse({
                    conversation_id: "conv_existing",
                    outcome: "reopened",
                    personal: false,
                }),
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));

        const takeover = await screen.findByRole("button", { name: copy.takeover });
        expect(
            screen.getByText(
                copy.takeoverHint
                    .replace("{name}", "Bruno Silva")
                    .replace("{shortName}", "Bruno"),
            ),
        ).toBeInTheDocument();
        await user.click(takeover);
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_existing`),
        );
        expect(openCalls(server)[0]?.body).toMatchObject({
            existing: "reopen",
            expected_version: 7,
        });
    });

    it("shows the assistant takeover hint and reopens the existing conversation in the department", async () => {
        const user = userEvent.setup();
        const server = installServer({
            check: () =>
                ({
                    status: 200,
                    body: preview({
                        existing: existingConversation({
                            attended_by: { kind: "agent", name: "Bia Assistant" },
                        }),
                        suggested: "reopen",
                    }),
                }),
            open: () =>
                openedResponse({
                    conversation_id: "conv_existing",
                    outcome: "reopened",
                    personal: false,
                }),
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));

        expect(
            await screen.findByText(copy.takeoverHintAssistant.replace("{name}", "Bia Assistant")),
        ).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: copy.takeover }));
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_existing`),
        );
        expect(openCalls(server)[0]?.body).toMatchObject({
            destination: { kind: "personal" },
            existing: "reopen",
            expected_version: 7,
            with_assistant: false,
        });
    });

    it("shows the personal tag and opens the requester's own personal conversation", async () => {
        const user = userEvent.setup();
        const server = installServer({
            check: () =>
                ({
                    status: 200,
                    body: preview({
                        existing: existingConversation({
                            scope: "personal",
                            department: null,
                            attended_by: { kind: "human", name: "Leo Mendes" },
                        }),
                        suggested: "reopen",
                    }),
                }),
            open: () =>
                openedResponse({ conversation_id: "conv_existing", outcome: "reopened", personal: true }),
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));

        expect(await screen.findByText(copy.personalTag)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: copy.separate })).toBeNull();
        expect(screen.queryByText(copy.takeover)).toBeNull();
        await user.click(screen.getByRole("button", { name: copy.open }));
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(
                `/orgs/${ORG}/inbox/internal/line/conv_existing`,
            ),
        );
        expect(openCalls(server)[0]?.body).toMatchObject({
            existing: "reopen",
            expected_version: 7,
        });
    });

    it("refreshes the card and asks for a new confirmation when the conversation changed", async () => {
        const user = userEvent.setup();
        const updated = existingConversation({
            version: 9,
            department: { id: "dep_support", name: "Support" },
            attended_by: { kind: "human", name: "Ana Beatriz" },
        });
        let opens = 0;
        const server = installServer({
            check: () =>
                ({
                    status: 200,
                    body: preview({
                        existing: existingConversation({
                            attended_by: { kind: "human", name: "Bruno Silva" },
                        }),
                        suggested: "reopen",
                    }),
                }),
            open: () => {
                opens += 1;
                if (opens === 1) {
                    return apiError(409, "conversation_changed", "changed", { existing: updated });
                }
                return openedResponse({
                    conversation_id: "conv_existing",
                    outcome: "taken_over",
                });
            },
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));
        await screen.findByRole("button", { name: copy.takeover });

        await user.click(screen.getByRole("button", { name: copy.takeover }));
        expect(await screen.findByText(copy.existingChangedTitle)).toBeInTheDocument();
        expect(screen.getByText(copy.existingChangedBody)).toBeInTheDocument();
        expect(screen.getByText("Support")).toBeInTheDocument();
        expect(
            screen.getByText(
                copy.takeoverHint
                    .replace("{name}", "Ana Beatriz")
                    .replace("{shortName}", "Ana"),
            ),
        ).toBeInTheDocument();

        await user.click(screen.getByRole("button", { name: copy.takeover }));
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_existing`),
        );
        expect(openCalls(server)).toHaveLength(2);
        expect(openCalls(server)[1]?.body).toMatchObject({ expected_version: 9 });
    });
});

describe("ActiveContactModal errors, usage and focus", () => {
    it.each([
        {
            label: "not on WhatsApp",
            status: 409,
            code: "not_on_channel",
            text: copy.errorNotOnWhatsApp,
        },
        {
            label: "invalid phone",
            status: 422,
            code: "invalid_phone",
            text: copy.errorIncomplete,
        },
    ])("renders a field error for $label without calling it unavailable", async ({ status, code, text }) => {
        const user = userEvent.setup();
        const server = installServer({
            check: () => apiError(status, code, "failure"),
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Use a new number/ }));
        await user.type(await screen.findByLabelText(copy.fieldPhone), "11912345678");
        await user.click(screen.getByRole("button", { name: copy.open }));

        const alert = await screen.findByRole("alert");
        expect(alert).toHaveTextContent(text);
        expect(alert).not.toHaveTextContent(copy.errorCheckUnavailable);
        expect(screen.getByLabelText(copy.fieldPhone)).toHaveAttribute("aria-invalid", "true");
        expect(openCalls(server)).toHaveLength(0);
        expect(screen.getByRole("dialog", { name: copy.title })).toBeInTheDocument();
    });

    it("shows the check unavailable banner, keeps the number and retries", async () => {
        const user = userEvent.setup();
        let attempts = 0;
        const server = installServer({
            check: () => {
                attempts += 1;
                if (attempts === 1) {
                    return apiError(503, "channel_check_failed", "unavailable");
                }
                return { status: 200, body: preview() };
            },
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Use a new number/ }));
        await user.type(await screen.findByLabelText(copy.fieldPhone), "11912345678");
        await user.click(screen.getByRole("button", { name: copy.open }));

        expect(await screen.findByText(copy.errorCheckUnavailable)).toBeInTheDocument();
        expect(screen.getByLabelText(copy.fieldPhone)).toHaveValue("(11) 91234-5678");
        expect(screen.queryByText(copy.errorNotOnWhatsApp)).toBeNull();

        await user.click(screen.getByRole("button", { name: copy.errorRetry }));
        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_new`),
        );
        expect(attempts).toBe(2);
        expect(openCalls(server)).toHaveLength(1);
    });

    it("shows the rate limit banner with its own message", async () => {
        const user = userEvent.setup();
        installServer({ check: () => apiError(429, "rate_limited", "slow down") });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Use a new number/ }));
        await user.type(await screen.findByLabelText(copy.fieldPhone), "11912345678");
        await user.click(screen.getByRole("button", { name: copy.open }));

        expect(await screen.findByText(copy.errorRateLimited)).toBeInTheDocument();
        expect(screen.queryByText(copy.errorNotOnWhatsApp)).toBeNull();
    });

    it("shows the disconnected line banner and offers another line", async () => {
        const user = userEvent.setup();
        const checkBodies: unknown[] = [];
        const server = installServer({
            check: (body) => {
                checkBodies.push(body);
                const request = body as { integration_id?: string | null };
                if (request.integration_id === "int_2") {
                    return apiError(409, "channel_disconnected", "offline", {
                        integration_id: "int_2",
                    });
                }
                const channels =
                    request.integration_id === "int_1"
                        ? [
                              {
                                  integration_id: "int_1",
                                  label: "Company line",
                                  personal_line: false,
                                  selected: true,
                              },
                              {
                                  integration_id: "int_2",
                                  label: "Backup line",
                                  personal_line: false,
                                  selected: false,
                              },
                          ]
                        : [
                              {
                                  integration_id: "int_1",
                                  label: "Company line",
                                  personal_line: false,
                                  selected: true,
                              },
                              {
                                  integration_id: "int_2",
                                  label: "Backup line",
                                  personal_line: false,
                                  selected: false,
                              },
                          ];
                return { status: 200, body: preview({ channels }) };
            },
        });
        renderModal();
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Juliana Prado/ }));
        await screen.findByRole("button", { name: copy.change });

        const dialog = screen.getByRole("dialog", { name: copy.title });
        const lineSelect = within(dialog).getByRole("combobox", { name: copy.fieldLine });
        await user.selectOptions(lineSelect, "int_2");

        expect(await screen.findByText(copy.errorLineDisconnected)).toBeInTheDocument();
        expect(screen.queryByText(copy.errorNotOnWhatsApp)).toBeNull();
        await user.click(screen.getByRole("button", { name: copy.chooseAnotherLine }));

        await waitFor(() =>
            expect(
                (checkBodies[checkBodies.length - 1] as { integration_id?: string }).integration_id,
            ).toBe("int_1"),
        );
        expect(screen.queryByText(copy.errorLineDisconnected)).toBeNull();
        expect(openCalls(server)).toHaveLength(0);
    });

    it("shows the no compatible line state and leads to Channels", async () => {
        const user = userEvent.setup();
        const onOpenChannels = vi.fn();
        installServer({ check: () => apiError(409, "not_compatible", "none") });
        renderModal({ canConfigureChannels: true, onOpenChannels });
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Use a new number/ }));
        await user.type(await screen.findByLabelText(copy.fieldPhone), "11912345678");
        await user.click(screen.getByRole("button", { name: copy.open }));

        expect(await screen.findByText(copy.noLineTitle)).toBeInTheDocument();
        expect(screen.getByText(copy.noLineBody)).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: copy.openChannels }));
        expect(onOpenChannels).toHaveBeenCalledTimes(1);
    });

    it("omits the Channels action and explains who to ask without permission", async () => {
        const user = userEvent.setup();
        installServer({ check: () => apiError(409, "not_compatible", "none") });
        renderModal({ canConfigureChannels: false });
        await openPicker(user);
        await user.click(screen.getByRole("option", { name: /Use a new number/ }));
        await user.type(await screen.findByLabelText(copy.fieldPhone), "11912345678");
        await user.click(screen.getByRole("button", { name: copy.open }));

        expect(await screen.findByText(copy.noLineBodyNoAccess)).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: copy.openChannels })).toBeNull();
    });

    it("opens explainers by focus, closes with Escape before the modal and returns focus", async () => {
        const user = userEvent.setup();
        installServer();
        renderModal();
        const dialog = await openModal(user);
        const trigger = within(dialog).getByRole("button", { name: copy["infoTarget.aria"] });

        await act(async () => {
            trigger.focus();
        });
        const tooltip = await screen.findByRole("tooltip");
        expect(tooltip).toHaveTextContent(copy.infoTarget);
        expect(trigger).toHaveAttribute("aria-expanded", "true");
        expect(dialog.contains(tooltip)).toBe(true);

        await user.keyboard("{Escape}");
        expect(screen.queryByRole("tooltip")).toBeNull();
        expect(trigger).toHaveFocus();
        expect(screen.getByRole("dialog", { name: copy.title })).toBeInTheDocument();

        await user.click(trigger);
        expect(await screen.findByRole("tooltip")).toBeInTheDocument();
        await user.click(screen.getByRole("heading", { name: copy.title }));
        expect(screen.queryByRole("tooltip")).toBeNull();

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(screen.getByRole("button", { name: "Open modal" })).toHaveFocus();
    });

    it("opens an explainer on hover, on touch tap and closes it on an outside tap", async () => {
        const user = userEvent.setup();
        installServer();
        renderModal();
        const dialog = await openModal(user);
        const trigger = within(dialog).getByRole("button", { name: copy["infoTarget.aria"] });

        fireEvent.mouseEnter(trigger);
        expect(await screen.findByRole("tooltip")).toBeInTheDocument();
        fireEvent.mouseLeave(trigger);
        await waitFor(() => expect(screen.queryByRole("tooltip")).toBeNull());

        fireEvent.pointerDown(trigger);
        fireEvent.click(trigger);
        const tooltip = await screen.findByRole("tooltip");
        expect(tooltip).toHaveTextContent(copy.infoTarget);
        fireEvent.pointerDown(screen.getByRole("heading", { name: copy.title }));
        expect(screen.queryByRole("tooltip")).toBeNull();
    });

    it("completes the flow with the keyboard only", async () => {
        const user = userEvent.setup();
        const server = installServer();
        renderModal();
        await user.click(screen.getByRole("button", { name: "Open modal" }));
        const dialog = await screen.findByRole("dialog", { name: copy.title });
        await waitForModalFocus();

        await user.tab();
        expect(within(dialog).getByRole("button", { name: copy["infoTarget.aria"] })).toHaveFocus();
        expect(await screen.findByRole("tooltip")).toBeInTheDocument();

        await user.tab();
        const combobox = within(dialog).getByRole("combobox", { name: copy.fieldTarget });
        expect(combobox).toHaveFocus();
        expect(screen.queryByRole("tooltip")).toBeNull();

        await user.keyboard("Carlos");
        await screen.findByRole("option", { name: /Carlos Menezes/ });
        await user.keyboard("{Enter}");
        await screen.findByRole("button", { name: copy.change });
        const dialogBody = screen.getByRole("dialog", { name: copy.title });
        await waitFor(() =>
            expect(within(dialogBody).getByRole("button", { name: copy.change })).toHaveFocus(),
        );
        const lineSelect = await within(dialogBody).findByRole("combobox", {
            name: copy.fieldLine,
        });

        await user.tab();
        expect(
            within(dialogBody).getByRole("button", { name: copy["infoLine.aria"] }),
        ).toHaveFocus();
        await user.tab();
        expect(lineSelect).toHaveFocus();
        await user.tab();
        expect(
            within(dialogBody).getByRole("button", { name: copy["infoDestination.aria"] }),
        ).toHaveFocus();
        await user.tab();
        expect(
            within(dialogBody).getByRole("radio", { name: new RegExp(copy.destinationPersonal) }),
        ).toHaveFocus();
        await user.tab();
        expect(within(dialogBody).getByRole("button", { name: copy.cancel })).toHaveFocus();
        await user.tab();
        const openButton = within(dialogBody).getByRole("button", { name: copy.open });
        expect(openButton).toHaveFocus();
        await user.keyboard("{Enter}");

        await waitFor(() =>
            expect(screen.getByTestId("location").textContent).toBe(`/orgs/${ORG}/inbox/conv_new`),
        );
        expect(openCalls(server)).toHaveLength(1);
    });

    it("closes the modal with Escape and returns focus to the opener", async () => {
        const user = userEvent.setup();
        installServer();
        renderModal();
        await openModal(user);
        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(screen.getByRole("button", { name: "Open modal" })).toHaveFocus();
    });

    it("preselects the initial contact when opened from contact details", async () => {
        const user = userEvent.setup();
        const server = installServer();
        renderModal({
            initialContact: {
                id: "ct_juliana",
                name: "Juliana Prado",
                phone: "+55 11 98765-4321",
            },
        });
        await user.click(screen.getByRole("button", { name: "Open modal" }));
        await screen.findByRole("dialog", { name: copy.title });
        expect(await screen.findByRole("button", { name: copy.change })).toBeInTheDocument();
        expect(checkCalls(server)).toHaveLength(1);
        expect(checkCalls(server)[0]?.body).toMatchObject({
            target: { kind: "contact", id: "ct_juliana" },
        });
    });

    it("renders the Portuguese catalogue when the locale is pt-BR", async () => {
        const user = userEvent.setup();
        installServer();
        const { setLocale } = await import("../../../i18n");
        setLocale("pt-BR");
        renderModal();
        await user.click(screen.getByRole("button", { name: "Open modal" }));
        const dialog = await screen.findByRole("dialog", { name: ptCopy.title });
        await waitForModalFocus();
        expect(within(dialog).getByRole("combobox", { name: ptCopy.fieldTarget })).toBeInTheDocument();
        await user.click(within(dialog).getByRole("button", { name: ptCopy.close }));
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
    });
});
