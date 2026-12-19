import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { clearAgentAvatarCache } from "../../api/agentAvatars";
import { clearAvatarCache } from "../../api/avatars";
import { setToken } from "../../api/client";
import type { InboxConversation } from "../../api/inbox";
import { clearPeopleCache } from "../../hooks/usePeople";
import { FakeServer } from "../../testing/server";
import { InboxConvItem } from "./InboxConvItem";

const NOW = Date.now();
const ACTOR = "actor_marina";

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "site",
        status: "open",
        external_peer: "site-peer",
        client_name: "Ana Paula",
        agent_name: "Bia Souza",
        agent: { id: "agent_1", name: "Bia Souza" },
        summary: null,
        target_department_id: "dep_1",
        assignee_id: null,
        version: 1,
        created_at: NOW - 600_000,
        updated_at: NOW - 60_000,
        last_message_at: NOW - 60_000,
        last_message: { text: "Hello there", at: NOW - 60_000, origin: "client", author_name: null },
        unread: 0,
        ...overrides,
    };
}

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:owner-${++objectUrlSequence}`);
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
    clearAgentAvatarCache();
    clearAvatarCache();
    clearPeopleCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAgentAvatarCache();
    clearAvatarCache();
    clearPeopleCache();
    setToken(null);
    vi.unstubAllGlobals();
});

function itemElement(item: InboxConversation) {
    return (
        <MemoryRouter>
            <ul>
                <InboxConvItem
                    conversation={item}
                    actorId={ACTOR}
                    actorName="Marina Souza"
                    departmentName="Reception"
                    now={NOW}
                />
            </ul>
        </MemoryRouter>
    );
}

function renderItem(item: InboxConversation) {
    return render(itemElement(item));
}

describe("InboxConvItem owner avatar", () => {
    it("renders the assistant owner avatar with its ring color and falls back to initials", async () => {
        new FakeServer()
            .respond("GET", "/agents/agent_1/avatar", {
                status: 200,
                text: "avatar-bytes",
                headers: {
                    "content-type": "image/png",
                    "cache-control": "private, max-age=3600, immutable",
                    etag: '"v1"',
                },
            })
            .install();
        const { container, rerender } = renderItem(
            conversation({
                agent_avatar_version: "v1",
                agent_avatar_border_color: "rose",
            }),
        );

        await waitFor(() => {
            expect(
                container.querySelector(".poph-conv-item__owner-avatar img")?.getAttribute("src"),
            ).toBe("blob:owner-1");
        });
        const owner = container.querySelector(".poph-conv-item__owner-avatar") as HTMLElement;
        expect(owner.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-rose)",
        );
        expect(container.querySelector(".poph-conv-item__avatar")).not.toBeNull();

        rerender(
            itemElement(
                conversation({
                    agent_avatar_version: null,
                    agent_avatar_border_color: null,
                }),
            ),
        );
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__owner-avatar img")).toBeNull();
        });
        const fallback = container.querySelector(".poph-conv-item__owner-avatar") as HTMLElement;
        expect(fallback.textContent).toBe("BS");
        expect(fallback.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-blue)",
        );
    });

    it("renders member owner initials on a member-owned line and on an assigned row", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 200,
                body: {
                    items: [
                        {
                            department_id: "dep_1",
                            actor_ids: ["user:alice"],
                            actors: [{ actor_id: "user:alice", display_name: "Alice Prado" }],
                        },
                    ],
                    next_cursor: null,
                },
            })
            .install();
        const { container, rerender } = renderItem(
            conversation({
                agent_id: null,
                agent_name: null,
                agent: null,
                channel_owner_actor_id: "user:alice",
            }),
        );

        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__owner-avatar")?.textContent).toBe(
                "AP",
            );
        });
        const member = container.querySelector(".poph-conv-item__owner-avatar") as HTMLElement;
        expect(member.querySelector("img")).toBeNull();
        expect(member.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );

        rerender(
            itemElement(
                conversation({
                    agent_id: null,
                    agent_name: null,
                    agent: null,
                    status: "transferred",
                    owner_type: "human",
                    assignee_id: "actor_leo",
                    assignee: { id: "actor_leo", name: "Leo Mendes" },
                }),
            ),
        );
        await waitFor(() => {
            expect(container.querySelector(".poph-conv-item__owner-avatar")?.textContent).toBe(
                "LM",
            );
        });
        expect(
            (container.querySelector(".poph-conv-item__owner-avatar") as HTMLElement).style.getPropertyValue(
                "--pop-screen-identity",
            ),
        ).toBe("var(--pop-identity-members)");
    });

    it("shows no owner avatar on a queue row", () => {
        const { container } = renderItem(
            conversation({
                status: "transferred",
                owner_type: "queue",
                transferred_at: NOW - 5 * 60_000,
            }),
        );

        expect(screen.getByText("5 min")).toBeInTheDocument();
        expect(container.querySelector(".poph-conv-item__owner-avatar")).toBeNull();
    });
});
