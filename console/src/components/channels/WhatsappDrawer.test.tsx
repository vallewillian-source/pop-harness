import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import type { Agent } from "../../api/agents";
import type { Integration } from "../../api/integrations";
import type { Department } from "../../api/structure";
import { clearPeopleCache } from "../../hooks/usePeople";
import { setLocale } from "../../i18n";
import { whatsapp as ptBRWhatsapp } from "../../i18n/pt-BR/whatsapp";
import { FakeServer } from "../../testing/server";
import type { ChannelOwner, WhatsappConnection } from "./channelData";
import { WhatsappDrawer } from "./WhatsappDrawer";

const ORG = "org_channels_drawer";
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

function connection(phone: string): WhatsappConnection {
    return {
        integration: {
            id: "int_1",
            agent_id: agent.id,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 1,
            has_secret: true,
            configuration: { phone },
        },
        agent,
        department: null,
        owner: { kind: "agent", agent },
        phone,
        instance: "instance_1",
        state: "connected",
        connected: true,
    };
}

function assistantLessConnection(phone: string): WhatsappConnection {
    return {
        integration: {
            id: "int_less",
            agent_id: null,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 3,
            has_secret: true,
            configuration: { phone, department_id: DEPARTMENT.id },
        },
        agent: null,
        department: DEPARTMENT,
        owner: { kind: "none", department: DEPARTMENT },
        phone,
        instance: "instance_less",
        state: "connected",
        connected: true,
    };
}

function memberConnection(
    phone: string,
    person = { actorId: "user:alice", name: "Alice Souza" },
): WhatsappConnection {
    const owner: ChannelOwner = { kind: "member", person };
    return {
        integration: {
            id: "int_member",
            agent_id: null,
            owner_kind: "member",
            owner_actor_id: person.actorId,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version: 4,
            has_secret: true,
            configuration: { phone },
        },
        agent: null,
        department: null,
        owner,
        phone,
        instance: "instance_member",
        state: "connected",
        connected: true,
    };
}

const PEOPLE = [
    { actorId: "user:alice", name: "Alice Souza" },
    { actorId: "user:bruno", name: "Bruno Lima" },
];

function respondMembers(server: FakeServer, people = PEOPLE): FakeServer {
    return server.respond("GET", `/admin/v1/orgs/${ORG}/members`, {
        status: 200,
        body: {
            items: [
                {
                    department_id: DEPARTMENT.id,
                    actor_ids: people.map((person) => person.actorId),
                    actors: people.map((person) => ({
                        actor_id: person.actorId,
                        display_name: person.name,
                    })),
                },
            ],
            next_cursor: null,
        },
    });
}

async function acceptChange() {
    const dialog = await screen.findByRole("dialog", {
        name: "Change who answers this number?",
    });
    fireEvent.click(within(dialog).getByRole("button", { name: "Confirm change" }));
    return dialog;
}

function mount(
    whatsapp: WhatsappConnection | null,
    callbacks: {
        onChangeDevice?: (connection: WhatsappConnection) => void;
        onDisconnect?: (connection: WhatsappConnection) => void;
        onSaved?: (integration: Integration) => void;
    } = {},
    data: { agents?: Agent[]; departments?: Department[] } = {},
) {
    return render(
        <WhatsappDrawer
            open
            orgId={ORG}
            connection={whatsapp}
            advanced={false}
            agents={data.agents ?? []}
            departments={data.departments ?? []}
            onOpenChange={vi.fn()}
            onSaved={callbacks.onSaved ?? vi.fn()}
            onDisconnect={callbacks.onDisconnect ?? vi.fn()}
            onChangeDevice={callbacks.onChangeDevice ?? vi.fn()}
            onOpenSchema={vi.fn()}
        />,
    );
}

afterEach(() => {
    cleanup();
    clearPeopleCache();
    act(() => setLocale("en-US"));
});

describe("WhatsappDrawer title", () => {
    it("shows the number formatted", () => {
        mount(connection("5521973900086"));

        expect(screen.getByText("Manage WhatsApp · +55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.queryByText(/5521973900086/)).toBeNull();
    });

    it("shows the number formatted in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount(connection("+5511999999999"));

        expect(
            screen.getByText(ptBRWhatsapp.manageTitle.replace("{phone}", "+55 (11) 99999-9999")),
        ).toBeInTheDocument();
    });

    it("keeps a number without a country code as it is", () => {
        mount(connection("(21) 97390-0086"));

        expect(screen.getByText("Manage WhatsApp · (21) 97390-0086")).toBeInTheDocument();
    });
});

describe("WhatsappDrawer assistant-less channel", () => {
    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it("shows No assistant selected, the department hint and hides auto answer", () => {
        mount(assistantLessConnection("5521973900086"));

        expect(screen.getByText("No assistant")).toBeInTheDocument();
        const select = screen.getByRole("combobox", { name: "Answered by" });
        expect(select).not.toBeDisabled();
        expect(select).toHaveValue("");
        expect(
            screen.getByText(
                "Messages to this number go to the Reception department queue in Conversations. Nobody replies automatically.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("Answer messages automatically")).toBeNull();
        expect(screen.queryByRole("switch")).toBeNull();
        expect(screen.getByRole("button", { name: "Change device (QR)" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Disconnect WhatsApp" })).toBeInTheDocument();
    });

    it("renders the assistant-less strings in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount(assistantLessConnection("5521973900086"));

        expect(screen.getByText(ptBRWhatsapp.noAssistantLinked)).toBeInTheDocument();
        expect(
            screen.getByText(
                ptBRWhatsapp.noAssistantLinkedHint.replace("{department}", "Reception"),
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText(ptBRWhatsapp.autoAnswer)).toBeNull();
    });

    it("checks the connection through the organization route", async () => {
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/state`, {
                status: 200,
                body: { state: "open", connection_state: "connected", phone: "5521973900086" },
            })
            .install();
        mount(assistantLessConnection("5521973900086"));

        fireEvent.click(screen.getByRole("button", { name: "Check now" }));

        await waitFor(() => {
            expect(
                server.callsFor(
                    "GET",
                    `/admin/v1/orgs/${ORG}/integrations/int_less/whatsapp/state`,
                ),
            ).toHaveLength(1);
        });
        expect(server.callsFor("GET", "/agents/")).toHaveLength(0);
        expect(await screen.findAllByText("Connected · Answering normally")).not.toHaveLength(0);
    });

    it("passes change device and disconnect without touching an assistant", () => {
        const onChangeDevice = vi.fn();
        const onDisconnect = vi.fn();
        const channel = assistantLessConnection("5521973900086");
        mount(channel, { onChangeDevice, onDisconnect });

        fireEvent.click(screen.getByRole("button", { name: "Change device (QR)" }));
        fireEvent.click(screen.getByRole("button", { name: "Disconnect WhatsApp" }));

        expect(onChangeDevice).toHaveBeenCalledWith(channel);
        expect(onDisconnect).toHaveBeenCalledWith(channel);
    });
});

const agentTwo: Agent = {
    ...agent,
    id: "agent_2",
    name: "Second assistant",
    slug: "second-assistant",
};

const DEPARTMENT_TWO: Department = {
    ...DEPARTMENT,
    id: "dept_billing",
    name: "Billing",
};

function assistedConnection(version = 1): WhatsappConnection {
    return {
        integration: {
            id: "int_1",
            agent_id: agent.id,
            kind: "whatsapp",
            status: "active",
            connection_state: "connected",
            version,
            has_secret: true,
            configuration: { phone: "5521973900086" },
        },
        agent,
        department: null,
        owner: { kind: "agent", agent },
        phone: "5521973900086",
        instance: "instance_1",
        state: "connected",
        connected: true,
    };
}

function updatedIntegration(
    agentId: string | null,
    departmentId?: string,
    version = 2,
): Integration {
    return {
        id: "int_1",
        agent_id: agentId,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version,
        has_secret: true,
        configuration: {
            phone: "5521973900086",
            ...(departmentId === undefined ? {} : { department_id: departmentId }),
        },
    };
}

function updatedMemberIntegration(actorId: string, version = 2): Integration {
    return {
        id: "int_member",
        agent_id: null,
        owner_kind: "member",
        owner_actor_id: actorId,
        kind: "whatsapp",
        status: "active",
        connection_state: "connected",
        version,
        has_secret: true,
        configuration: { phone: "5521973900086" },
    };
}

describe("WhatsappDrawer assistant switch", () => {
    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it("switches the assistant through the org PATCH with If-Match after confirmation", async () => {
        const onSaved = vi.fn();
        const server = new FakeServer()
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: updatedIntegration(agentTwo.id),
            })
            .install();
        mount(assistedConnection(), { onSaved }, { agents: [agent, agentTwo], departments: [DEPARTMENT] });

        fireEvent.change(screen.getByRole("combobox", { name: "Answered by" }), {
            target: { value: `agent:${agentTwo.id}` },
        });
        expect(
            screen.getByText("Ongoing conversations on this number move to Second assistant."),
        ).toBeInTheDocument();
        expect(
            server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
        ).toHaveLength(0);

        fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Change who answers this number?",
        });
        expect(
            within(dialog).getByText(
                "Ongoing conversations on this number move to Second assistant.",
            ),
        ).toBeInTheDocument();
        expect(
            server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
        ).toHaveLength(0);
        fireEvent.click(within(dialog).getByRole("button", { name: "Confirm change" }));

        await waitFor(() => {
            expect(
                server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
            ).toHaveLength(1);
        });
        const call = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_1`,
        )[0];
        expect(call?.headers["if-match"]).toBe("1");
        expect(call?.body).toEqual({ agent_id: agentTwo.id });
        await waitFor(() => expect(onSaved).toHaveBeenCalledTimes(1));
    });

    it("requires a department for no assistant and sends it with agent_id null", async () => {
        const server = new FakeServer()
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: updatedIntegration(null, DEPARTMENT.id),
            })
            .install();
        mount(
            assistedConnection(),
            {},
            { agents: [agent, agentTwo], departments: [DEPARTMENT, DEPARTMENT_TWO] },
        );

        fireEvent.change(screen.getByRole("combobox", { name: "Answered by" }), {
            target: { value: "" },
        });
        const save = screen.getByRole("button", { name: "Save changes" });
        expect(save).toBeDisabled();
        expect(screen.getByText("Choose the department to continue.")).toBeInTheDocument();
        const departmentSelect = screen.getByRole("combobox", {
            name: "Department that receives the conversations",
        });
        expect(departmentSelect).toHaveValue("");

        fireEvent.change(departmentSelect, { target: { value: DEPARTMENT.id } });
        expect(save).not.toBeDisabled();
        expect(
            screen.getByText("Ongoing conversations move to the Reception queue."),
        ).toBeInTheDocument();

        fireEvent.click(save);
        const dialog = await screen.findByRole("dialog", {
            name: "Change who answers this number?",
        });
        expect(
            within(dialog).getByText("Ongoing conversations move to the Reception queue."),
        ).toBeInTheDocument();
        fireEvent.click(within(dialog).getByRole("button", { name: "Confirm change" }));
        await waitFor(() => {
            expect(
                server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
            ).toHaveLength(1);
        });
        const call = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_1`,
        )[0];
        expect(call?.headers["if-match"]).toBe("1");
        expect(call?.body).toEqual({
            agent_id: null,
            config_json: { department_id: DEPARTMENT.id },
        });
    });

    it("rereads the integration on 412 and warns before retrying with the fresh version", async () => {
        let patches = 0;
        const server = new FakeServer()
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`, () => {
                patches += 1;
                if (patches === 1) {
                    return {
                        status: 412,
                        body: {
                            code: "version_conflict",
                            message: "stale version",
                            details: { expected_version: 1, current_version: 5 },
                        },
                    };
                }
                return { status: 200, body: updatedIntegration(agentTwo.id, undefined, 6) };
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: updatedIntegration(agent.id, undefined, 5),
            })
            .install();
        mount(assistedConnection(1), {}, { agents: [agent, agentTwo], departments: [DEPARTMENT] });

        fireEvent.change(screen.getByRole("combobox", { name: "Answered by" }), {
            target: { value: `agent:${agentTwo.id}` },
        });
        fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
        await acceptChange();

        expect(
            await screen.findByText("The state changed between reading and saving, try again."),
        ).toBeInTheDocument();
        await waitFor(() => {
            expect(
                server.callsFor("GET", `/admin/v1/orgs/${ORG}/integrations/int_1`),
            ).toHaveLength(1);
        });

        fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
        await acceptChange();
        await waitFor(() => {
            expect(
                server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
            ).toHaveLength(2);
        });
        const calls = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_1`,
        );
        expect(calls.map((call) => call.headers["if-match"])).toEqual(["1", "5"]);
        expect(calls[1]?.body).toEqual({ agent_id: agentTwo.id });
    });
});

describe("WhatsappDrawer member-owned channels", () => {
    afterEach(() => {
        vi.unstubAllGlobals();
    });

    it("shows member as Answered by, hides auto answer and department, and keeps the option out of people", () => {
        respondMembers(new FakeServer()).install();
        const channel = memberConnection("5521973900086", {
            actorId: "user:ghost",
            name: "ghost",
        });
        mount(channel, {}, { agents: [agent], departments: [DEPARTMENT] });

        const select = screen.getByRole("combobox", { name: "Answered by" });
        expect(select).toHaveValue("member:user:ghost");
        expect(
            within(select).getByRole("option", { name: "ghost" }),
        ).toBeInTheDocument();
        expect(
            screen.getByText("Conversations go to ghost's Comigo, with no automatic reply."),
        ).toBeInTheDocument();
        const avatar = document.querySelector(".poph-ch-drawer__member .sofa-avatar");
        expect(avatar).not.toBeNull();
        expect(avatar?.getAttribute("style") ?? "").toContain("--pop-identity-members");
        expect(screen.queryByText("Answer messages automatically")).toBeNull();
        expect(screen.queryByRole("switch")).toBeNull();
        expect(
            screen.queryByRole("combobox", {
                name: "Department that receives the conversations",
            }),
        ).toBeNull();
    });

    it("switches an assistant channel to a member with confirmation and no status", async () => {
        const onSaved = vi.fn();
        const server = respondMembers(new FakeServer())
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: updatedMemberIntegration("user:alice"),
            })
            .install();
        mount(
            assistedConnection(),
            { onSaved },
            { agents: [agent, agentTwo], departments: [DEPARTMENT] },
        );
        await screen.findByRole("option", { name: "Alice Souza" });

        fireEvent.change(screen.getByRole("combobox", { name: "Answered by" }), {
            target: { value: "member:user:alice" },
        });
        expect(
            screen.getByText(
                "Open conversations on this number move to Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(screen.queryByText("Answer messages automatically")).toBeNull();
        expect(
            screen.queryByRole("combobox", {
                name: "Department that receives the conversations",
            }),
        ).toBeNull();

        fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Change who answers this number?",
        });
        expect(
            within(dialog).getByText(
                "Open conversations on this number move to Alice Souza's Comigo, with no automatic reply.",
            ),
        ).toBeInTheDocument();
        expect(
            server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
        ).toHaveLength(0);
        fireEvent.click(within(dialog).getByRole("button", { name: "Confirm change" }));

        await waitFor(() => {
            expect(
                server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
            ).toHaveLength(1);
        });
        const call = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_1`,
        )[0];
        expect(call?.headers["if-match"]).toBe("1");
        expect(call?.body).toEqual({ owner_actor_id: "user:alice" });
        await waitFor(() => expect(onSaved).toHaveBeenCalledTimes(1));
        await waitFor(() =>
            expect(
                screen.getByRole("combobox", { name: "Answered by" }),
            ).toHaveValue("member:user:alice"),
        );
    });

    it("switches a member channel to an assistant with confirmation", async () => {
        const server = respondMembers(new FakeServer())
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_member`, {
                status: 200,
                body: {
                    ...updatedIntegration(agentTwo.id, undefined, 5),
                    id: "int_member",
                },
            })
            .install();
        mount(
            memberConnection("5521973900086"),
            {},
            { agents: [agent, agentTwo], departments: [DEPARTMENT] },
        );

        fireEvent.change(screen.getByRole("combobox", { name: "Answered by" }), {
            target: { value: `agent:${agentTwo.id}` },
        });
        expect(
            screen.getByText("Ongoing conversations on this number move to Second assistant."),
        ).toBeInTheDocument();
        expect(screen.getByText("Answer messages automatically")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Change who answers this number?",
        });
        fireEvent.click(within(dialog).getByRole("button", { name: "Confirm change" }));

        await waitFor(() => {
            expect(
                server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_member`),
            ).toHaveLength(1);
        });
        const call = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_member`,
        )[0];
        expect(call?.headers["if-match"]).toBe("4");
        expect(call?.body).toEqual({ agent_id: agentTwo.id });
    });

    it("switches a member channel to no assistant with department and agent_id null", async () => {
        const server = respondMembers(new FakeServer())
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_member`, {
                status: 200,
                body: {
                    ...updatedIntegration(null, DEPARTMENT.id, 5),
                    id: "int_member",
                },
            })
            .install();
        mount(
            memberConnection("5521973900086"),
            {},
            { agents: [agent], departments: [DEPARTMENT] },
        );

        fireEvent.change(screen.getByRole("combobox", { name: "Answered by" }), {
            target: { value: "" },
        });
        const departmentSelect = screen.getByRole("combobox", {
            name: "Department that receives the conversations",
        });
        fireEvent.change(departmentSelect, { target: { value: DEPARTMENT.id } });
        expect(
            screen.getByText("Ongoing conversations move to the Reception queue."),
        ).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
        const dialog = await screen.findByRole("dialog", {
            name: "Change who answers this number?",
        });
        fireEvent.click(within(dialog).getByRole("button", { name: "Confirm change" }));

        await waitFor(() => {
            expect(
                server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_member`),
            ).toHaveLength(1);
        });
        const call = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_member`,
        )[0];
        expect(call?.body).toEqual({
            agent_id: null,
            config_json: { department_id: DEPARTMENT.id },
        });
    });

    it("never sends status for a member selection in the advanced mode", async () => {
        const server = respondMembers(new FakeServer())
            .respond("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`, {
                status: 200,
                body: updatedMemberIntegration("user:alice"),
            })
            .install();
        render(
            <WhatsappDrawer
                open
                orgId={ORG}
                connection={assistedConnection()}
                advanced
                agents={[agent, agentTwo]}
                departments={[DEPARTMENT]}
                onOpenChange={vi.fn()}
                onSaved={vi.fn()}
                onDisconnect={vi.fn()}
                onChangeDevice={vi.fn()}
                onOpenSchema={vi.fn()}
            />,
        );
        await screen.findByRole("option", { name: "Alice Souza" });
        expect(screen.getByRole("button", { name: "Save changes" })).not.toBeDisabled();

        fireEvent.change(screen.getByRole("combobox", { name: "Answered by" }), {
            target: { value: "member:user:alice" },
        });
        fireEvent.click(screen.getByRole("button", { name: "Save changes" }));
        await acceptChange();
        await waitFor(() => {
            expect(
                server.callsFor("PATCH", `/admin/v1/orgs/${ORG}/integrations/int_1`),
            ).toHaveLength(1);
        });
        const call = server.callsFor(
            "PATCH",
            `/admin/v1/orgs/${ORG}/integrations/int_1`,
        )[0];
        expect(call?.body).toEqual({ owner_actor_id: "user:alice" });
    });
});
