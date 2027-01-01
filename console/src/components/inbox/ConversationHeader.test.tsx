import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import type { InboxConversation } from "../../api/inbox";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { departmentTone } from "../departments/DepartmentAvatar";
import type { ConversationAbilities } from "./conversationData";
import { ConversationControlStrip } from "./ConversationControlStrip";
import { ConversationHeader } from "./ConversationHeader";

const ABILITIES: ConversationAbilities = {
    canReply: true,
    canTakeover: true,
    canHandback: true,
    canAssignSelf: true,
    canAssignOthers: true,
    canClose: true,
    canReopen: true,
    canMarkRead: true,
};

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "peer",
        client_name: "Ana Paula",
        agent_name: "Bia",
        summary: null,
        target_department_id: null,
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
        ...overrides,
    };
}

function renderHeader(
    owner: "ai" | "queue" | "human" | "closed",
    overrides: Partial<InboxConversation> = {},
    opts: { departmentName?: string; departmentId?: string | null } = {},
) {
    return render(
        <MemoryRouter>
            <ConversationHeader
                conversation={conversation({
                    status: owner === "queue" ? "transferred" : owner === "closed" ? "closed" : "open",
                    assignee_id: owner === "human" ? "actor_1" : null,
                    ...overrides,
                })}
                channelLabel="WhatsApp"
                departmentName={opts.departmentName ?? "Reception"}
                departmentId={opts.departmentId}
                owner={owner}
                abilities={ABILITIES}
                busy={false}
                onHandback={vi.fn()}
                onAssign={vi.fn()}
                onClose={vi.fn()}
                onMarkRead={vi.fn()}
                onReopen={vi.fn()}
            />
        </MemoryRouter>,
    );
}

function renderStrip(owner: "ai" | "queue" | "human" | "closed", personal = false) {
    return render(
        <ConversationControlStrip
            owner={owner}
            agentName="Bia"
            actorName="Marina"
            departmentName="Reception"
            abilities={ABILITIES}
            busy={false}
            personal={personal}
            onTakeover={vi.fn()}
            onHandback={vi.fn()}
        />,
    );
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:avatar-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
    clearAvatarCache();
    clearPeopleCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    clearPeopleCache();
    setToken(null);
    vi.unstubAllGlobals();
});

function peopleServer(people: Array<{ actor_id: string; display_name: string }> = []) {
    return new FakeServer()
        .respond("GET", "/admin/v1/orgs/org_1/members", {
            status: 200,
            body: {
                items: [
                    {
                        department_id: "dep_1",
                        actor_ids: people.map((person) => person.actor_id),
                        actors: people,
                    },
                ],
                next_cursor: null,
            },
        })
        .install();
}

function mobileViewport() {
    vi.stubGlobal(
        "matchMedia",
        vi.fn((query: string) => ({
            matches: query.includes("max-width: 768px"),
            media: query,
            addEventListener: vi.fn(),
            removeEventListener: vi.fn(),
        })),
    );
}

function avatarServer() {
    return new FakeServer()
        .respond("GET", "/avatar", (call) => ({
            status: 200,
            text: "image-bytes",
            headers: {
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
                etag: `"${call.url.split("v=")[1] ?? "v1"}"`,
            },
        }))
        .install();
}

describe("single takeover button", () => {
    it("removes takeover from the header in AI and queue states", () => {
        for (const owner of ["ai", "queue"] as const) {
            const view = renderHeader(owner);
            expect(
                screen.queryByRole("button", { name: /Take over|Assume/ }),
            ).toBeNull();
            view.unmount();
        }
    });

    it("keeps Reopen in the header when the conversation is closed", () => {
        renderHeader("closed");
        expect(screen.getByRole("button", { name: "Reopen" })).toBeInTheDocument();
    });

    it("offers takeover only in the strip in AI and queue states", () => {
        for (const owner of ["ai", "queue"] as const) {
            const view = render(
                <MemoryRouter>
                    <ConversationHeader
                        conversation={conversation({
                            status: owner === "queue" ? "transferred" : "open",
                            assignee_id: null,
                        })}
                        channelLabel="WhatsApp"
                        departmentName="Reception"
                        owner={owner}
                        abilities={ABILITIES}
                        busy={false}
                        onHandback={vi.fn()}
                        onAssign={vi.fn()}
                        onClose={vi.fn()}
                        onMarkRead={vi.fn()}
                        onReopen={vi.fn()}
                    />
                    <ConversationControlStrip
                        owner={owner}
                        agentName="Bia"
                        actorName="Marina"
                        departmentName="Reception"
                        abilities={ABILITIES}
                        busy={false}
                        onTakeover={vi.fn()}
                        onHandback={vi.fn()}
                    />
                </MemoryRouter>,
            );
            const takeover = screen.getAllByRole("button", { name: "Take over now" });
            expect(takeover).toHaveLength(1);
            expect(takeover[0]).toHaveClass("poph-conv-strip__cta");
            expect(takeover[0]?.querySelector("svg")).toHaveAttribute("width", "12");
            view.unmount();
        }
    });

    it("renders handback in the strip in the human state", () => {
        renderStrip("human");
        expect(screen.getByRole("button", { name: "Hand back to AI" })).toHaveClass(
            "poph-conv-strip__cta",
        );
    });

    it("keeps the strip action rendered at narrow widths", () => {
        vi.stubGlobal(
            "matchMedia",
            vi.fn((query: string) => ({
                matches: query.includes("max-width: 768px"),
                media: query,
                addEventListener: vi.fn(),
                removeEventListener: vi.fn(),
            })),
        );
        renderStrip("ai");
        const button = screen.getByRole("button", { name: "Take over now" });
        expect(button).toBeInTheDocument();
    });
});

describe("personal conversation header", () => {
    it("shows the Personal tag in the header and hides handback and assign from the menu", async () => {
        const user = userEvent.setup();
        renderHeader("human", {
            personal: true,
            agent_id: "agent_1",
            agent_name: "Bia",
            assignee_id: "actor_1",
            status: "open",
        });

        const tag = screen.getByRole("note", {
            name: "Personal conversation: only you see it",
        });
        expect(tag).toHaveClass("poph-conv-head__tag");
        expect(tag).toHaveTextContent("Personal");

        await user.click(screen.getByRole("button", { name: "More actions" }));
        const menu = await screen.findByRole("menu", { name: "More actions" });
        expect(within(menu).queryByRole("menuitem", { name: "Hand back to assistant" })).toBeNull();
        expect(within(menu).queryByRole("menuitem", { name: "Assign" })).toBeNull();
        expect(within(menu).getByRole("menuitem", { name: "Mark as read" })).toBeInTheDocument();
        expect(within(menu).getByRole("menuitem", { name: "Close" })).toBeInTheDocument();
    });

    it("shows the Personal tag on the mobile header too", () => {
        mobileViewport();
        renderHeader("human", {
            personal: true,
            assignee_id: "actor_1",
            status: "open",
        });
        expect(
            screen.getByRole("note", { name: "Personal conversation: only you see it" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Personal")).toBeInTheDocument();
    });

    it("hides the strip actions on a personal conversation", () => {
        renderStrip("human", true);
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
        renderStrip("ai", true);
        expect(screen.queryByRole("button", { name: "Take over now" })).toBeNull();
    });
});

describe("conversation header avatar", () => {
    it("shows the contact picture as a plain avatar without a ring and 36px desktop size", async () => {
        const server = avatarServer();
        const { container } = renderHeader(
            "ai",
            {
                integration_id: "int_1",
                external_peer: "5511000000000",
                avatar_version: "v1",
            },
        );
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-head__avatar img")).not.toBeNull();
        });
        const avatar = container.querySelector(".poph-conv-head__avatar") as HTMLElement;
        const image = avatar.querySelector("img") as HTMLImageElement;
        expect(image.getAttribute("src")).toBe("blob:avatar-1");
        expect(image).toHaveAttribute("alt", "");
        expect(avatar.style.width).toBe("36px");
        expect(avatar.style.height).toBe("36px");
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe("");
        expect(avatar.classList.contains("poph-avatar--plain")).toBe(true);
        const calls = server.callsFor("GET", "/conversations/conv_1/avatar");
        expect(calls).toHaveLength(1);
        expect(calls[0]?.url).toContain("kind=contact&v=v1");
        expect(calls[0]?.url).not.toMatch(/https?:|whatsapp|facebook|pps\.whatsapp\.net/i);
    });

    it("uses the group picture at 32px on the phone header", async () => {
        vi.stubGlobal(
            "matchMedia",
            vi.fn((query: string) => ({
                matches: query.includes("max-width: 768px"),
                media: query,
                addEventListener: vi.fn(),
                removeEventListener: vi.fn(),
            })),
        );
        const server = avatarServer();
        const { container } = renderHeader(
            "ai",
            {
                integration_id: "int_1",
                external_peer: "120363000000000000@g.us",
                client_name: "Reception Team",
                avatar_version: "group-v1",
            },
        );
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-head__avatar img")).not.toBeNull();
        });
        const avatar = container.querySelector(".poph-conv-head__avatar") as HTMLElement;
        expect(avatar.style.width).toBe("32px");
        expect(avatar.style.height).toBe("32px");
        expect(avatar.querySelector("img")?.getAttribute("src")).toBe("blob:avatar-1");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        expect(server.callsFor("GET", "/avatar")[0]?.url).toContain(
            "kind=contact&v=group-v1",
        );
    });

    it("never fetches for site conversations, missing integrations or missing versions", () => {
        const server = avatarServer();
        const cases: Partial<InboxConversation>[] = [
            {
                channel: "site",
                integration_id: "int_1",
                external_peer: "site-peer",
                avatar_version: "v1",
            },
            {
                channel: "whatsapp",
                integration_id: null,
                external_peer: "5511000000000",
                avatar_version: "v1",
            },
            {
                channel: "whatsapp",
                integration_id: "int_1",
                external_peer: "5511000000000",
                avatar_version: null,
            },
        ];
        for (const overrides of cases) {
            const view = renderHeader("ai", overrides);
            expect(view.container.querySelector(".poph-conv-head__avatar img")).toBeNull();
            expect(
                view.container.querySelector(".poph-conv-head__avatar .sofa-avatar__initials"),
            ).not.toBeNull();
            view.unmount();
        }
        expect(server.callsFor("GET", "/avatar")).toHaveLength(0);
    });
});

describe("conversation header subtitle", () => {
    it("shows the contact phone formatted next to the channel", () => {
        renderHeader("ai", { external_peer: "5521973900086" });

        expect(screen.getByText("WhatsApp · +55 (21) 97390-0086")).toBeInTheDocument();
        expect(screen.queryByText(/5521973900086/)).toBeNull();
    });

    it.each(["123@lid", "120363000000000000@g.us", "11988887777"])(
        "keeps the peer %j as it is",
        (peer) => {
            renderHeader("ai", { external_peer: peer });

            expect(screen.getByText(`WhatsApp · ${peer}`)).toBeInTheDocument();
        },
    );

    it("shows only the channel when there is no peer", () => {
        renderHeader("ai", { external_peer: null });

        expect(screen.getByText("WhatsApp")).toBeInTheDocument();
        expect(screen.queryByText(/^WhatsApp ·/)).toBeNull();
    });
});

describe("conversation header department avatar", () => {
    it("renders the filled department avatar with the tone and initial of the department", () => {
        const { container } = renderHeader(
            "ai",
            { target_department_id: "dep_sales" },
            { departmentName: "Sales", departmentId: "dep_sales" },
        );

        const avatar = container.querySelector(".poph-department-avatar");
        expect(avatar).not.toBeNull();
        expect(avatar).toHaveClass(
            `poph-department-avatar--tone-${departmentTone("dep_sales")}`,
        );
        expect(avatar?.textContent).toBe("S");
        expect(screen.getByText("SALES")).toBeInTheDocument();
    });

    it("derives the filled tone from the conversation department when no id prop is given", () => {
        const { container } = renderHeader(
            "ai",
            { target_department_id: "dep_1" },
            { departmentName: "Reception" },
        );

        const avatar = container.querySelector(".poph-department-avatar");
        expect(avatar).not.toBeNull();
        expect(avatar).toHaveClass(
            `poph-department-avatar--tone-${departmentTone("dep_1")}`,
        );
        expect(avatar?.textContent).toBe("R");
    });

    it("renders no department avatar when the conversation has no department", () => {
        for (const departmentName of ["", "  "]) {
            const view = renderHeader("ai", {}, { departmentName, departmentId: null });
            expect(view.container.querySelector(".poph-department-avatar")).toBeNull();
            expect(screen.getByRole("heading", { name: "Ana Paula" })).toBeInTheDocument();
            view.unmount();
        }
    });
});

describe("conversation header without an assistant", () => {
    it("shows the no-assistant tag and no assistant name or avatar", () => {
        const { container } = renderHeader("queue", {
            agent_id: null,
            agent_name: null,
            agent: { id: "agent_hidden", name: "Bia" },
        });

        expect(screen.getByText("No assistant")).toHaveClass("poph-conv-head__tag");
        expect(screen.queryByText("Bia")).toBeNull();
        expect(container.querySelector(".poph-conv-head__avatar")).not.toBeNull();
        expect(container.querySelector(".poph-conv-head__avatar")?.className).toContain(
            "poph-avatar--plain",
        );
        expect(container.querySelector(".poph-conv-head__identity .sofa-avatar")).toBe(
            container.querySelector(".poph-conv-head__avatar"),
        );
    });

    it("hides handback from the mobile menu without an assistant and keeps it with an agent", async () => {
        const user = userEvent.setup();
        vi.stubGlobal(
            "matchMedia",
            vi.fn((query: string) => ({
                matches: query.includes("max-width: 768px"),
                media: query,
                addEventListener: vi.fn(),
                removeEventListener: vi.fn(),
            })),
        );
        const withoutAssistant = renderHeader("human", {
            agent_id: null,
            agent_name: null,
        });
        await user.click(screen.getByRole("button", { name: "More actions" }));
        const menu = await screen.findByRole("menu", { name: "More actions" });
        expect(screen.queryByRole("menuitem", { name: "Hand back to assistant" })).toBeNull();
        expect(menu).toBeInTheDocument();
        withoutAssistant.unmount();

        renderHeader("human", { agent_id: "agent_1", agent_name: "Bia" });
        await user.click(screen.getByRole("button", { name: "More actions" }));
        expect(
            await screen.findByRole("menuitem", { name: "Hand back to assistant" }),
        ).toBeInTheDocument();
    });

    it("offers handback in the mobile menu for a queued conversation with an assistant", async () => {
        const user = userEvent.setup();
        mobileViewport();
        renderHeader("queue", { agent_id: "agent_1", agent_name: "Bia" });
        await user.click(screen.getByRole("button", { name: "More actions" }));
        expect(
            await screen.findByRole("menuitem", { name: "Hand back to assistant" }),
        ).toBeInTheDocument();
    });

    it("hides handback in the mobile menu for a queued conversation without an assistant", async () => {
        const user = userEvent.setup();
        mobileViewport();
        renderHeader("queue", { agent_id: null, agent_name: null });
        await user.click(screen.getByRole("button", { name: "More actions" }));
        expect(await screen.findByRole("menu", { name: "More actions" })).toBeInTheDocument();
        expect(
            screen.queryByRole("menuitem", { name: "Hand back to assistant" }),
        ).toBeNull();
    });

    it("shows the member WhatsApp label instead of no assistant in the header", async () => {
        peopleServer([{ actor_id: "user:alice", display_name: "Alice Prado" }]);
        renderHeader("human", {
            agent_id: null,
            agent_name: null,
            channel_owner_actor_id: "user:alice",
            assignee_id: "user:alice",
            status: "transferred",
        });

        expect(
            await screen.findByText("Alice Prado's WhatsApp", {
                selector: ".poph-conv-head__tag",
            }),
        ).toBeInTheDocument();
        expect(screen.queryByText("No assistant")).toBeNull();
    });

    it("shows the member WhatsApp label in the mobile subtitle and hides handback", async () => {
        mobileViewport();
        peopleServer([{ actor_id: "user:alice", display_name: "Alice Prado" }]);
        renderHeader(
            "human",
            {
                agent_id: null,
                agent_name: null,
                channel_owner_actor_id: "user:alice",
                assignee_id: "user:alice",
                status: "transferred",
            },
            { departmentName: "Reception" },
        );

        expect(
            await screen.findByText("Alice Prado's WhatsApp · Reception"),
        ).toBeInTheDocument();
        expect(screen.queryByText(/No assistant/)).toBeNull();
        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "More actions" }));
        expect(await screen.findByRole("menu", { name: "More actions" })).toBeInTheDocument();
        expect(
            screen.queryByRole("menuitem", { name: "Hand back to assistant" }),
        ).toBeNull();
    });

    it("falls back to the actor id when the people request fails", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 500,
                body: { code: "internal", message: "members unavailable" },
            })
            .install();
        renderHeader("human", {
            agent_id: null,
            agent_name: null,
            channel_owner_actor_id: "user:ghost",
            assignee_id: "user:ghost",
            status: "transferred",
        });

        expect(
            await screen.findByText("ghost's WhatsApp", {
                selector: ".poph-conv-head__tag",
            }),
        ).toBeInTheDocument();
        expect(server.callsFor("GET", "/members")).toHaveLength(1);
        expect(screen.queryByText("No assistant")).toBeNull();
    });
});
