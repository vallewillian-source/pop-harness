import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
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
        agentId?: string | null;
        agentName?: string;
        devicePaused?: boolean;
        onTakeover?: () => void;
        onHandback?: () => void;
    } = {},
) {
    return render(
        <ConversationControlStrip
            owner={owner}
            agentName={agentProps.agentName ?? "Bia"}
            actorName="Marina Souza"
            departmentName="Reception"
            abilities={ABILITIES}
            busy={false}
            onTakeover={agentProps.onTakeover ?? vi.fn()}
            onHandback={agentProps.onHandback ?? vi.fn()}
            orgId="org_1"
            agentId={agentProps.agentId === undefined ? "agent_1" : agentProps.agentId}
            agentAvatarVersion={agentProps.agentAvatarVersion}
            agentAvatarBorderColor={agentProps.agentAvatarBorderColor}
            devicePaused={agentProps.devicePaused}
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

    it("shows the handled-on-phone state with take over and hand back in queue", async () => {
        const { container } = renderStrip("queue", { devicePaused: true });
        expect(screen.getByText("Handled on the phone")).toBeInTheDocument();
        expect(screen.getByText(/Bia paused/)).toBeInTheDocument();
        expect(screen.getByText("HUMAN MODE")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Take over now" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Hand back to AI" })).toBeInTheDocument();
        expect(container.querySelector(".poph-conv-strip--device")).not.toBeNull();
    });

    it("keeps the queue state without hand back when the phone did not write last", () => {
        renderStrip("queue", { devicePaused: false });
        expect(screen.getByText("Waiting for an attendant in the department")).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
        expect(screen.getByRole("button", { name: "Take over now" })).toBeInTheDocument();
    });

    it("wires the phone-state actions to take over and hand back", async () => {
        const onTakeover = vi.fn();
        const onHandback = vi.fn();
        renderStrip("queue", { devicePaused: true, onTakeover, onHandback });
        await userEvent.setup().click(screen.getByRole("button", { name: "Take over now" }));
        expect(onTakeover).toHaveBeenCalledTimes(1);
        await userEvent.setup().click(screen.getByRole("button", { name: "Hand back to AI" }));
        expect(onHandback).toHaveBeenCalledTimes(1);
    });

    it("hides handback, the label and the assistant avatar without an assistant", () => {
        const server = agentServer();
        const human = renderStrip("human", { agentId: null, agentName: "Bia" });
        expect(screen.queryByRole("button", { name: "Hand back to AI" })).toBeNull();
        expect(screen.getByText(/No assistant/)).toBeInTheDocument();
        expect(screen.queryByText(/Bia/)).toBeNull();
        expect(
            stripAvatar(human.container).style.getPropertyValue("--pop-screen-identity"),
        ).toBe("var(--pop-identity-members)");
        human.unmount();

        const queue = renderStrip("queue", { agentId: null, agentName: "Bia" });
        expect(screen.getByText(/No assistant/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Take over now" })).toBeInTheDocument();
        expect(queue.container.querySelector(".poph-conv-strip__avatar")).toBeNull();
        queue.unmount();

        const ai = renderStrip("ai", { agentId: null, agentName: "Bia" });
        expect(screen.getByText("No assistant")).toBeInTheDocument();
        expect(ai.container.querySelector(".poph-conv-strip__avatar")).toBeNull();
        expect(server.callsFor("GET", "/agents/agent_1/avatar")).toHaveLength(0);
    });
});
