import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, waitFor } from "@testing-library/react";
import { clearAgentAvatarCache } from "../../api/agentAvatars";
import { setToken } from "../../api/client";
import { setLocale } from "../../i18n";
import { FakeServer } from "../../testing/server";
import type { ConversationAbilities } from "./conversationData";
import { ConversationControlStrip } from "./ConversationControlStrip";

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

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

beforeEach(() => {
    setLocale("en-US");
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:agent-${++objectUrlSequence}`);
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
    setToken("poph_test_token");
});

afterEach(() => {
    clearAgentAvatarCache();
    setToken(null);
    vi.unstubAllGlobals();
});

function agentServer() {
    return new FakeServer()
        .respond("GET", "/agents/agent_1/avatar", {
            status: 200,
            text: "agent-image-bytes",
            headers: {
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
                etag: '"ver_1"',
            },
        })
        .install();
}

function renderStrip(
    owner: "human" | "ai" | "queue" | "closed",
    agentProps: {
        agentAvatarVersion?: string | null;
        agentAvatarBorderColor?: string | null;
    } = {},
) {
    return render(
        <ConversationControlStrip
            owner={owner}
            agentName="Bia"
            actorName="Marina Souza"
            departmentName="Reception"
            abilities={ABILITIES}
            busy={false}
            onTakeover={vi.fn()}
            onHandback={vi.fn()}
            orgId="org_1"
            agentId="agent_1"
            {...agentProps}
        />,
    );
}

function stripAvatar(container: HTMLElement): HTMLElement {
    return container.querySelector(".poph-conv-strip__avatar") as HTMLElement;
}

describe("conversation control strip agent avatar", () => {
    it("shows the custom agent photo with the chosen ring when the AI owns the conversation", async () => {
        const server = agentServer();
        const { container } = renderStrip("ai", {
            agentAvatarVersion: "ver_1",
            agentAvatarBorderColor: "amber",
        });

        await waitFor(() => {
            expect(stripAvatar(container).querySelector("img")).not.toBeNull();
        });
        const avatar = stripAvatar(container);
        expect(avatar.querySelector("img")?.getAttribute("src")).toMatch(/^blob:/);
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-amber)",
        );
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(1);
    });

    it("shows the custom agent photo with the chosen ring while the conversation waits in queue", async () => {
        agentServer();
        const { container } = renderStrip("queue", {
            agentAvatarVersion: "ver_1",
            agentAvatarBorderColor: "teal",
        });

        await waitFor(() => {
            expect(stripAvatar(container).querySelector("img")).not.toBeNull();
        });
        expect(stripAvatar(container).style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-teal)",
        );
    });

    it("keeps initials with the default blue ring for the AI without a photo", () => {
        const server = agentServer();
        const { container } = renderStrip("ai", { agentAvatarBorderColor: null });

        const avatar = stripAvatar(container);
        expect(avatar.querySelector("img")).toBeNull();
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--poph-agent-ring-blue)",
        );
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(0);
    });

    it("keeps the purple members ring for the human owner and never fetches the agent photo", () => {
        const server = agentServer();
        const { container } = renderStrip("human", {
            agentAvatarVersion: "ver_1",
            agentAvatarBorderColor: "teal",
        });

        const avatar = stripAvatar(container);
        expect(avatar.querySelector("img")).toBeNull();
        expect(avatar.style.getPropertyValue("--pop-screen-identity")).toBe(
            "var(--pop-identity-members)",
        );
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(0);
    });
});
