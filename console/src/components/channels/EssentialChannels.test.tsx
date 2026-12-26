import { afterEach, describe, expect, it, vi } from "vitest";
import {
    act,
    cleanup,
    fireEvent,
    render,
    screen,
    waitFor,
    within,
} from "@testing-library/react";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import type { Agent } from "../../api/agents";
import type { Department } from "../../api/structure";
import { setLocale } from "../../i18n";
import { channels as ptBRChannels } from "../../i18n/pt-BR/channels";
import { whatsapp as ptBRWhatsapp } from "../../i18n/pt-BR/whatsapp";
import type { ChannelOwner, WhatsappConnection } from "./channelData";
import { EssentialChannels } from "./EssentialChannels";

const ORG = "org_channels_cards";
const DEPARTMENT: Department = {
    id: "dept_reception",
    org_id: ORG,
    name: "Reception",
    description: "",
    status: "active",
    version: 1,
    created_at: 1,
    updated_at: 1,
};

const agent: Agent = {
    id: "agent_1",
    org_id: ORG,
    name: "Example assistant",
    slug: "example-assistant",
    description: "",
    status: "active",
    default_department_id: null,
    human_handoff_department_id: null,
    version: 1,
    created_at: 1,
    updated_at: 1,
};

function connection(id: string, phone: string, state = "connected"): WhatsappConnection {
    return {
        integration: {
            id,
            agent_id: agent.id,
            kind: "whatsapp",
            status: "active",
            connection_state: state,
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent,
        department: null,
        owner: { kind: "agent", agent },
        phone,
        instance: `instance_${id}`,
        state,
        connected: state === "connected",
    };
}

function assistantLessConnection(
    id: string,
    phone: string,
    department: Department | null = DEPARTMENT,
    state = "connected",
): WhatsappConnection {
    return {
        integration: {
            id,
            agent_id: null,
            kind: "whatsapp",
            status: "active",
            connection_state: state,
            version: 1,
            has_secret: true,
            configuration: {
                phone,
                ...(department === null ? {} : { department_id: department.id }),
            },
        },
        agent: null,
        department,
        owner: { kind: "none", department },
        phone,
        instance: `instance_${id}`,
        state,
        connected: state === "connected",
    };
}

function memberConnection(
    id: string,
    phone: string,
    name = "Alice Souza",
    state = "connected",
): WhatsappConnection {
    const owner: ChannelOwner = {
        kind: "member",
        person: { actorId: "user:alice", name },
    };
    return {
        integration: {
            id,
            agent_id: null,
            owner_kind: "member",
            owner_actor_id: "user:alice",
            kind: "whatsapp",
            status: "active",
            connection_state: state,
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent: null,
        department: null,
        owner,
        phone,
        instance: `instance_${id}`,
        state,
        connected: state === "connected",
    };
}

function pendingConnection(id: string, assistant: Agent | null = agent): WhatsappConnection {
    return {
        integration: {
            id,
            agent_id: assistant === null ? null : assistant.id,
            kind: "whatsapp",
            status: "active",
            connection_state: "connecting",
            version: 1,
            has_secret: true,
            configuration: {},
        },
        agent: assistant,
        department: null,
        owner:
            assistant === null
                ? { kind: "none", department: null }
                : { kind: "agent", agent: assistant },
        phone: "",
        instance: `instance_${id}`,
        state: "connecting",
        connected: false,
        unfinished: true,
    };
}

type MountHandlers = {
    onManageWhatsapp?: (connection: WhatsappConnection) => void;
    onReconnect?: (connection: WhatsappConnection) => void;
    onDisconnect?: (connection: WhatsappConnection) => void;
    onDiscard?: (connection: WhatsappConnection) => void | Promise<void>;
    contactSourceIds?: readonly string[];
    onOpenContacts?: (integrationId: string) => void;
};

function mount(
    channels: WhatsappConnection[],
    onAddNumber: () => void = vi.fn(),
    handlers: MountHandlers = {},
) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/channels`]}>
            <Routes>
                <Route
                    path="/orgs/:orgId/channels"
                    element={
                        <EssentialChannels
                            orgId={ORG}
                            whatsappChannels={channels}
                            site={null}
                            matrix={null}
                            onManageWhatsapp={handlers.onManageWhatsapp ?? vi.fn()}
                            onReconnect={handlers.onReconnect ?? vi.fn()}
                            onAddNumber={onAddNumber}
                            onDisconnect={handlers.onDisconnect}
                            onDiscard={handlers.onDiscard}
                            onOpenSite={vi.fn()}
                            onCopySite={vi.fn()}
                            onOpenElement={vi.fn()}
                            contactSourceIds={handlers.contactSourceIds}
                            onOpenContacts={handlers.onOpenContacts}
                        />
                    }
                />
                <Route
                    path="/orgs/:orgId/agents/:agentId/*"
                    element={<LocationLabel label="agent route" />}
                />
                <Route
                    path="/orgs/:orgId/channels/whatsapp/connect"
                    element={<LocationLabel label="connect route" />}
                />
            </Routes>
        </MemoryRouter>,
    );
}

function LocationLabel({ label }: { label: string }) {
    const location = useLocation();
    return <output data-testid="where">{`${label} ${location.pathname}`}</output>;
}

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
    act(() => setLocale("en-US"));
});

describe("EssentialChannels phone display", () => {
    it("shows the single WhatsApp number formatted", () => {
        mount([connection("int_1", "5521973900086")]);

        expect(screen.getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.queryByText("5521973900086")).toBeNull();
        expect(screen.getByText("Number")).toBeInTheDocument();
    });

    it("shows every number formatted when there is more than one", () => {
        mount([
            connection("int_1", "5521973900086"),
            connection("int_2", "+5511999999999", "disconnected"),
        ]);

        expect(screen.getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByText("+55 (11) 99999-9999")).toBeInTheDocument();
        expect(screen.queryByText("5521973900086")).toBeNull();
    });

    it("keeps a number without a country code as it is", () => {
        mount([connection("int_1", "(21) 97390-0086")]);

        expect(screen.getByText("(21) 97390-0086")).toBeInTheDocument();
    });

    it("shows the formatted number in the mobile line", () => {
        mount([connection("int_1", "5521973900086")]);

        expect(
            document.querySelector(".poph-ch-card__mobile-line")?.textContent,
        ).toBe("+55 (21) 97390-0086 · Example assistant");
    });
});

describe("EssentialChannels assistant-less channels", () => {
    it("shows the no-owner warning chip, choose owner and department without an assistant chip", () => {
        const onManage = vi.fn();
        mount([assistantLessConnection("int_less", "5521973900086")], vi.fn(), {
            onManageWhatsapp: onManage,
        });

        expect(screen.getByText("No owner")).toBeInTheDocument();
        expect(screen.getByText("Department: Reception")).toBeInTheDocument();
        expect(document.querySelector(".poph-ch-agent")).toBeNull();
        expect(screen.queryByRole("button", { name: /Example assistant/ })).toBeNull();
        expect(screen.queryByTestId("where")).toBeNull();
        fireEvent.click(screen.getByRole("button", { name: "Choose owner" }));
        expect(onManage).toHaveBeenCalledTimes(1);
    });

    it("shows the assistant-less channel in the formatted mobile line with the department", () => {
        mount([assistantLessConnection("int_less", "5521973900086")]);

        expect(
            document.querySelector(".poph-ch-card__mobile-line")?.textContent,
        ).toBe(
            "+55 (21) 97390-0086 · No owner · Department: Reception",
        );
    });

    it("lists mixed channels with the no-owner chip, department and the assistant tag", () => {
        mount([
            connection("int_1", "5521973900086"),
            assistantLessConnection("int_less", "+5511999999999"),
        ]);

        expect(screen.getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.getByText("+55 (11) 99999-9999")).toBeInTheDocument();
        expect(screen.getByText("Example assistant")).toBeInTheDocument();
        expect(screen.getByText("No owner")).toBeInTheDocument();
        expect(screen.getByText("Department: Reception")).toBeInTheDocument();
    });

    it("shows the no-owner chip in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount([assistantLessConnection("int_less", "5521973900086")]);

        expect(screen.getByText(ptBRChannels.noOwner)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: ptBRChannels.chooseOwner })).toBeInTheDocument();
        expect(
            screen.getByText(
                ptBRChannels.departmentLabel.replace("{department}", "Reception"),
            ),
        ).toBeInTheDocument();
    });

    it("keeps the other-number action available for the assistant-less channel", () => {
        const onAddNumber = vi.fn();
        mount([assistantLessConnection("int_less", "5521973900086")], onAddNumber);

        fireEvent.click(screen.getByRole("button", { name: "Another number" }));
        expect(onAddNumber).toHaveBeenCalledTimes(1);
    });
});

function connectionRow(id: string): HTMLElement {
    const row = document.querySelector(`[data-integration-id="${id}"]`);
    if (!(row instanceof HTMLElement)) throw new Error(`missing row ${id}`);
    return row;
}

describe("EssentialChannels several numbers", () => {
    it("gives each number its own manage and disconnect actions", () => {
        const onManage = vi.fn();
        const onDisconnect = vi.fn();
        const first = connection("int_1", "5521973900086");
        const second = connection("int_2", "+5511999999999");
        const third = assistantLessConnection("int_less", "+5511888888888");
        mount([first, second, third], vi.fn(), {
            onManageWhatsapp: onManage,
            onDisconnect,
        });

        expect(within(connectionRow("int_1")).getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(within(connectionRow("int_1")).getByText("Example assistant")).toBeInTheDocument();
        expect(within(connectionRow("int_1")).getByRole("button", { name: "Manage" })).toBeInTheDocument();
        expect(within(connectionRow("int_1")).getByRole("button", { name: "Disconnect WhatsApp" })).toBeInTheDocument();
        expect(within(connectionRow("int_less")).getByText("No owner")).toBeInTheDocument();
        expect(within(connectionRow("int_less")).getByText("Department: Reception")).toBeInTheDocument();
        expect(screen.queryByText("You can add other numbers whenever you want.")).toBeNull();
        expect(screen.getByRole("button", { name: "Another number" })).toBeInTheDocument();

        fireEvent.click(within(connectionRow("int_2")).getByRole("button", { name: "Manage" }));
        expect(onManage).toHaveBeenCalledWith(second);
        fireEvent.click(within(connectionRow("int_less")).getByRole("button", { name: "Disconnect WhatsApp" }));
        expect(onDisconnect).toHaveBeenCalledWith(third);
        expect(onDisconnect).toHaveBeenCalledTimes(1);
    });

    it("shows unfinished connections with continue and discard confirmation", async () => {
        const onReconnect = vi.fn();
        const onDiscard = vi.fn(async () => undefined);
        const pending = pendingConnection("int_pending");
        mount([pending, connection("int_1", "5521973900086")], vi.fn(), {
            onReconnect,
            onDiscard,
        });

        expect(screen.getByText("Unfinished connection")).toBeInTheDocument();
        expect(within(connectionRow("int_pending")).getByText("Unfinished connection")).toBeInTheDocument();
        fireEvent.click(within(connectionRow("int_pending")).getByRole("button", { name: "Continue" }));
        expect(onReconnect).toHaveBeenCalledWith(pending);

        fireEvent.click(within(connectionRow("int_pending")).getByRole("button", { name: "Discard" }));
        const dialog = await screen.findByRole("dialog", { name: "Discard this connection?" });
        fireEvent.click(within(dialog).getByRole("button", { name: "Discard" }));
        await waitFor(() => expect(onDiscard).toHaveBeenCalledWith(pending));
        await waitFor(() => expect(screen.queryByRole("dialog", { name: "Discard this connection?" })).toBeNull());
    });

    it("warns about duplicate connected numbers per row and disconnects that row", () => {
        const onDisconnect = vi.fn();
        const first = connection("int_a", "5521973900086");
        const second = assistantLessConnection("int_b", "+5521973900086");
        mount([first, second], vi.fn(), { onDisconnect });

        expect(within(connectionRow("int_a")).getByText("This number is already in use")).toBeInTheDocument();
        expect(
            within(connectionRow("int_a")).getByText(
                "+55 (21) 97390-0086 is already connected to No assistant. Each number can have only one assistant.",
            ),
        ).toBeInTheDocument();
        expect(
            within(connectionRow("int_b")).getByText(
                "+55 (21) 97390-0086 is already connected to Example assistant. Each number can have only one assistant.",
            ),
        ).toBeInTheDocument();

        fireEvent.click(
            within(connectionRow("int_b")).getByRole("button", { name: "Disconnect this number" }),
        );
        expect(onDisconnect).toHaveBeenCalledWith(second);
    });
});

describe("EssentialChannels member-owned channels", () => {
    it("shows the member chip with the avatar and name without an assistant chip", () => {
        mount([memberConnection("int_member", "5521973900086")]);

        expect(screen.getByText("Alice Souza")).toBeInTheDocument();
        expect(document.querySelector(".poph-ch-agent")).toBeNull();
        const avatar = document.querySelector(".poph-ch-member .sofa-avatar");
        expect(avatar).not.toBeNull();
        expect(avatar?.getAttribute("style") ?? "").toContain("--pop-identity-members");
        expect(
            document.querySelector(".poph-ch-card__mobile-line")?.textContent,
        ).toBe("+55 (21) 97390-0086 · Alice Souza");
        expect(screen.queryByRole("button", { name: "Choose owner" })).toBeNull();
    });

    it("shows the member chip and choose owner in the several-number rows", () => {
        const onManage = vi.fn();
        mount(
            [
                memberConnection("int_member", "5521973900086"),
                assistantLessConnection("int_less", "+5511999999999"),
            ],
            vi.fn(),
            { onManageWhatsapp: onManage },
        );

        expect(within(connectionRow("int_member")).getByText("Alice Souza")).toBeInTheDocument();
        expect(
            within(connectionRow("int_member")).queryByText("No owner"),
        ).toBeNull();
        expect(within(connectionRow("int_member")).queryByRole("button", { name: "Choose owner" })).toBeNull();
        expect(within(connectionRow("int_less")).getByText("No owner")).toBeInTheDocument();
        fireEvent.click(
            within(connectionRow("int_less")).getByRole("button", { name: "Choose owner" }),
        );
        expect(onManage).toHaveBeenCalledTimes(1);
        expect(onManage.mock.calls[0]?.[0]?.integration.id).toBe("int_less");
    });

    it("names a member holder in the duplicate-number warning and disconnects only that row", () => {
        const onDisconnect = vi.fn();
        const member = memberConnection("int_member", "5521973900086");
        const assistant = connection("int_assistant", "+5521973900086");
        mount([member, assistant], vi.fn(), { onDisconnect });

        expect(
            within(connectionRow("int_assistant")).getByText(
                "+55 (21) 97390-0086 is already connected to Alice Souza's WhatsApp. Each number can have only one assistant.",
            ),
        ).toBeInTheDocument();
        expect(
            within(connectionRow("int_member")).getByText(
                "+55 (21) 97390-0086 is already connected to Example assistant. Each number can have only one assistant.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText(/already connected to No assistant/)).toBeNull();

        fireEvent.click(
            within(connectionRow("int_member")).getByRole("button", { name: "Disconnect this number" }),
        );
        expect(onDisconnect).toHaveBeenCalledWith(member);
        expect(onDisconnect).toHaveBeenCalledTimes(1);
    });

    it("renders the member duplicate warning in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount([
            memberConnection("int_member", "5521973900086"),
            connection("int_assistant", "+5521973900086"),
        ]);

        const expected = ptBRWhatsapp.numberInUseSameOrg
            .replace("{phone}", "+55 (21) 97390-0086")
            .replace(
                "{channel}",
                ptBRChannels.memberLineName.replace("{name}", "Alice Souza"),
            );
        expect(
            within(connectionRow("int_assistant")).getByText(expected),
        ).toBeInTheDocument();
    });
});

describe("EssentialChannels narrow layout", () => {
    it("moves the per-row actions into the row menu on narrow screens", async () => {
        stubCompactViewport();
        const onManage = vi.fn();
        mount(
            [
                connection("int_1", "5521973900086"),
                connection("int_2", "+5511999999999"),
            ],
            vi.fn(),
            { onManageWhatsapp: onManage },
        );

        expect(
            within(connectionRow("int_1")).queryByRole("button", { name: "Manage" }),
        ).toBeNull();
        fireEvent.click(
            within(connectionRow("int_1")).getByRole("button", { name: /actions/i }),
        );
        fireEvent.click(await screen.findByRole("menuitem", { name: "Manage" }));
        expect(onManage).toHaveBeenCalledWith(connection("int_1", "5521973900086"));
    });

    it("keeps the department visible outside the hidden card hint", () => {
        stubCompactViewport();
        mount([
            connection("int_1", "5521973900086"),
            assistantLessConnection("int_less", "+5511977776666"),
        ]);

        const assistantLess = connectionRow("int_less");
        const department = within(assistantLess).getByText("Department: Reception");
        expect(department.className).toBe("poph-ch-card__connection-department");
        expect(department.classList.contains("poph-ch-card__hint")).toBe(false);
        expect(assistantLess.querySelector(".poph-ch-card__hint")).toBeNull();
        expect(within(connectionRow("int_1")).queryByRole("button", { name: "Manage" })).toBeNull();
        expect(within(assistantLess).queryByRole("button", { name: "Disconnect WhatsApp" })).toBeNull();
        expect(
            within(assistantLess).getByRole("button", { name: /actions/i }),
        ).toBeInTheDocument();
    });
});

describe("EssentialChannels multi-number row layout", () => {
    it("gives the information column its own line before the per-row actions", () => {
        mount([
            connection("int_1", "5521973900086"),
            connection("int_2", "+5511999999999"),
            assistantLessConnection("int_less", "+5511977776666"),
        ]);

        const phones: Record<string, string> = {
            int_1: "+55 (21) 97390-0086",
            int_2: "+55 (11) 99999-9999",
            int_less: "+55 (11) 97777-6666",
        };
        for (const [id, phoneText] of Object.entries(phones)) {
            const row = connectionRow(id);
            const top = row.querySelector(".poph-ch-card__connection-row");
            const info = row.querySelector(".poph-ch-card__connection-info");
            const actions = row.querySelector(".poph-ch-card__connection-actions");
            expect(top).not.toBeNull();
            expect(info?.parentElement).toBe(top);
            expect(actions?.parentElement).toBe(row);
            expect(top?.contains(actions ?? null)).toBe(false);
            expect(info?.contains(actions ?? null)).toBe(false);
            expect(top?.children).toHaveLength(1);
            expect(Array.from(row.children).slice(0, 2)).toEqual([top, actions]);
            expect(within(row).getByText(phoneText)).toBeInTheDocument();
            expect(within(row).getByRole("button", { name: "Manage" })).toBeInTheDocument();
            expect(
                within(row).getByRole("button", { name: "Disconnect WhatsApp" }),
            ).toBeInTheDocument();
        }

        expect(
            within(connectionRow("int_2")).getByText("Example assistant"),
        ).toBeInTheDocument();
        expect(
            within(connectionRow("int_less")).getByText("No owner"),
        ).toBeInTheDocument();
        expect(
            within(connectionRow("int_less")).getByText("Department: Reception"),
        ).toBeInTheDocument();
        const phone = connectionRow("int_1").querySelector(
            ".poph-ch-card__connection-row .poph-ch-card__connection-phone",
        );
        expect(phone?.parentElement?.className).toBe("poph-ch-card__connection-info");
    });
});

describe("EssentialChannels contacts action", () => {
    it("shows a Contacts button on the single channel card when the channel has contacts", () => {
        const onOpenContacts = vi.fn();
        mount([connection("int_1", "5521973900086")], vi.fn(), {
            contactSourceIds: ["int_1"],
            onOpenContacts,
        });
        const button = screen.getByRole("button", { name: "Contacts" });
        fireEvent.click(button);
        expect(onOpenContacts).toHaveBeenCalledWith("int_1");
    });

    it("does not show the Contacts action for a single channel without contacts capability", () => {
        mount([connection("int_1", "5521973900086")]);
        expect(screen.queryByRole("button", { name: "Contacts" })).toBeNull();
    });

    it("shows the Contacts action only on the rows whose channel has contacts", () => {
        const onOpenContacts = vi.fn();
        mount(
            [
                connection("int_1", "5521973900086"),
                connection("int_2", "+5511999999999"),
            ],
            vi.fn(),
            { contactSourceIds: ["int_1"], onOpenContacts },
        );
        expect(
            within(connectionRow("int_1")).getByRole("button", { name: "Contacts" }),
        ).toBeInTheDocument();
        expect(
            within(connectionRow("int_2")).queryByRole("button", { name: "Contacts" }),
        ).toBeNull();
        fireEvent.click(
            within(connectionRow("int_1")).getByRole("button", { name: "Contacts" }),
        );
        expect(onOpenContacts).toHaveBeenCalledWith("int_1");
    });

    it("puts Contacts in each row menu on narrow screens only for channels with contacts", async () => {
        stubCompactViewport();
        const onOpenContacts = vi.fn();
        mount(
            [
                connection("int_1", "5521973900086"),
                connection("int_2", "+5511999999999"),
            ],
            vi.fn(),
            { contactSourceIds: ["int_2"], onOpenContacts },
        );
        fireEvent.click(
            within(connectionRow("int_1")).getByRole("button", { name: /actions/i }),
        );
        expect(screen.queryByRole("menuitem", { name: "Contacts" })).toBeNull();
        fireEvent.keyDown(document.activeElement ?? document.body, { key: "Escape" });
        fireEvent.click(
            within(connectionRow("int_2")).getByRole("button", { name: /actions/i }),
        );
        fireEvent.click(await screen.findByRole("menuitem", { name: "Contacts" }));
        expect(onOpenContacts).toHaveBeenCalledWith("int_2");
    });
});

function stubCompactViewport() {
    vi.stubGlobal("matchMedia", (query: string) => ({
        matches: query.includes("max-width: 780px"),
        media: query,
        onchange: null,
        addEventListener: vi.fn(),
        removeEventListener: vi.fn(),
        addListener: vi.fn(),
        removeListener: vi.fn(),
        dispatchEvent: vi.fn(),
    }));
}
