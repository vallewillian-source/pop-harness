jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { clearAvatarCache } from "@console/api/avatars";
import { setToken } from "@console/api/client";
import type { ConversationAbilities } from "@console/components/inbox/conversationData";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import {
    ConversationControlStrip,
    type ConversationControlStripProps,
} from "./ConversationControlStrip";

const createObjectURL = jest.fn();
const revokeObjectURL = jest.fn();
let objectUrlSequence = 0;

type AvatarResponse = {
    status: number;
    bytes?: string;
};

function stubAvatarFetch(
    respond: (url: string) => AvatarResponse = () => ({ status: 200, bytes: "image-bytes" }),
) {
    const calls: string[] = [];
    const fetchMock = jest.fn(async (input: RequestInfo | URL) => {
        const url =
            typeof input === "string"
                ? input
                : input instanceof URL
                  ? input.toString()
                  : input.url;
        calls.push(url);
        const result = respond(url);
        return {
            status: result.status,
            ok: result.status >= 200 && result.status < 300,
            headers: new Headers({
                "content-type": "image/png",
                "cache-control": "private, max-age=60",
            }),
            blob: async () => new Blob([result.bytes ?? ""]),
            arrayBuffer: async () => new TextEncoder().encode(result.bytes ?? "").buffer,
            text: async () => result.bytes ?? "",
        } as unknown as Response;
    });
    globalThis.fetch = fetchMock as unknown as typeof fetch;
    return { calls, fetchMock };
}

const WRITER: ConversationAbilities = {
    canReply: true,
    canTakeover: true,
    canHandback: true,
    canAssignSelf: true,
    canAssignOthers: false,
    canClose: true,
    canReopen: true,
    canMarkRead: true,
};

const VIEWER: ConversationAbilities = {
    canReply: false,
    canTakeover: false,
    canHandback: false,
    canAssignSelf: false,
    canAssignOthers: false,
    canClose: false,
    canReopen: false,
    canMarkRead: true,
};

function stripElement(overrides: Partial<ConversationControlStripProps> = {}): ReactElement {
    const props: ConversationControlStripProps = {
        owner: "human",
        agentName: "Bia",
        actorName: "B Operator",
        departmentName: "Sales",
        abilities: WRITER,
        busy: false,
        onTakeover: jest.fn(),
        onHandback: jest.fn(),
        orgId: "org_1",
        agentId: "agent_1",
        ...overrides,
    };
    return (
        <ThemeProvider>
            <I18nProvider>
                <ConversationControlStrip {...props} />
            </I18nProvider>
        </ThemeProvider>
    );
}

function renderStrip(overrides: Partial<ConversationControlStripProps> = {}): ReactElement {
    return stripElement(overrides);
}

beforeEach(() => {
    setLocale("en-US");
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
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken(null);
});

describe("ConversationControlStrip", () => {
    it("shows the human owner, agent paused body and hand back action", async () => {
        const onHandback = jest.fn();
        await render(renderStrip({ onHandback }));
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "You took over this conversation",
        );
        expect(screen.getByTestId("conversation-control-body").props.children).toBe(
            "Bia paused",
        );
        expect(screen.getByText("HUMAN MODE")).toBeTruthy();
        const button = screen.getByTestId("conversation-control-handback");
        expect(button.props.accessibilityLabel).toBe("Hand back to AI");
        await fireEvent.press(button);
        expect(onHandback).toHaveBeenCalledTimes(1);
        expect(screen.queryByTestId("conversation-control-takeover")).toBeNull();
    });

    it("hides hand back without an assistant or without the ability", async () => {
        const withoutAssistant = await render(
            renderStrip({ agentId: null, agentName: "", owner: "human" }),
        );
        expect(screen.getByTestId("conversation-control-body").props.children).toBe(
            "No assistant",
        );
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        await withoutAssistant.unmount();

        await render(renderStrip({ abilities: { ...WRITER, canHandback: false } }));
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
    });

    it("shows the AI owner and turns over on take over", async () => {
        const onTakeover = jest.fn();
        await render(renderStrip({ owner: "ai", onTakeover }));
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "Bia is leading the conversation",
        );
        expect(screen.getByTestId("conversation-control-body").props.children).toBe(
            "Take over the conversation to reply as a human attendant.",
        );
        expect(screen.getByText("AI ACTIVE")).toBeTruthy();
        const button = screen.getByTestId("conversation-control-takeover");
        expect(button.props.accessibilityLabel).toBe("Take over now");
        await fireEvent.press(button);
        expect(onTakeover).toHaveBeenCalledTimes(1);
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
    });

    it("falls back to the assistant tag when the agent name is empty", async () => {
        await render(renderStrip({ owner: "ai", agentName: "  " }));
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "AI ASSISTANT is leading the conversation",
        );
    });

    it("shows the queue state with the department and take over", async () => {
        const onTakeover = jest.fn();
        await render(renderStrip({ owner: "queue", onTakeover }));
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "Waiting for an attendant in the department",
        );
        expect(screen.getByTestId("conversation-control-body").props.children).toBe(
            "Bia transferred to Sales",
        );
        expect(screen.getByText("IN QUEUE")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-control-takeover"));
        expect(onTakeover).toHaveBeenCalledTimes(1);
    });

    it("shows queue without an assistant with the unassigned label and no avatar", async () => {
        await render(
            renderStrip({ owner: "queue", agentId: null, agentName: "", departmentName: "" }),
        );
        expect(screen.getByTestId("conversation-control-body").props.children).toBe(
            "No assistant · All departments",
        );
        expect(screen.queryByTestId("conversation-control-avatar")).toBeNull();
    });

    it("shows the AI unassigned badge without an assistant", async () => {
        await render(renderStrip({ owner: "ai", agentId: null, agentName: "" }));
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "No assistant",
        );
        expect(screen.getByText("UNASSIGNED")).toBeTruthy();
        expect(screen.queryByTestId("conversation-control-avatar")).toBeNull();
    });

    it("shows the closed state without actions", async () => {
        await render(renderStrip({ owner: "closed" }));
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "Conversation closed · Reopen to hand back to the AI or reply",
        );
        expect(screen.getByText("CLOSED")).toBeTruthy();
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        expect(screen.queryByTestId("conversation-control-takeover")).toBeNull();
        expect(screen.queryByTestId("conversation-control-avatar")).toBeNull();
    });

    it("renders borderless with the card fill", async () => {
        await render(renderStrip());
        const strip = screen.getByTestId("conversation-control-strip");
        expect(positiveBorderWidths(strip.props.style)).toEqual([]);
        expect(flattenedStyle(strip.props.style).backgroundColor).toBe(darkTokens.popSurfaceCard);
    });

    it("hides actions for a read-only viewer and blocks them while busy", async () => {
        const onTakeover = jest.fn();
        const viewer = await render(
            renderStrip({ owner: "ai", abilities: VIEWER, onTakeover }),
        );
        expect(screen.queryByTestId("conversation-control-takeover")).toBeNull();
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        await viewer.unmount();

        await render(renderStrip({ owner: "ai", busy: true, onTakeover }));
        const button = screen.getByTestId("conversation-control-takeover");
        expect(button.props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.press(button);
        expect(onTakeover).not.toHaveBeenCalled();
    });
});

describe("ConversationControlStrip assistant avatars", () => {
    it("shows the assistant photo with the chosen ring when the assistant leads the conversation", async () => {
        const fetchStub = stubAvatarFetch();
        await render(
            renderStrip({
                owner: "ai",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "emerald",
            }),
        );

        const image = await screen.findByTestId("conversation-control-avatar-image");
        expect(image.props.source).toEqual({ uri: "blob:avatar-1" });
        const avatar = screen.getByTestId("conversation-control-avatar");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.pophAgentRingEmerald,
        );
        expect(fetchStub.calls).toHaveLength(1);
        expect(fetchStub.calls[0]).toContain("/admin/v1/orgs/org_1/agents/agent_1/avatar");
        expect(fetchStub.calls[0]).toContain("v=ver_1");
    });

    it("keeps initials and a valid fallback ring without a photo or with an unknown ring colour", async () => {
        const fetchStub = stubAvatarFetch();
        await render(
            renderStrip({
                owner: "queue",
                agentAvatarVersion: null,
                agentAvatarBorderColor: "purple",
            }),
        );

        const avatar = screen.getByTestId("conversation-control-avatar");
        const style = StyleSheet.flatten(avatar.props.style);
        expect(style.borderColor).toBe(darkTokens.pophAgentRingBlue);
        expect(style.borderColor).toMatch(/^#[0-9a-f]{6}$/i);
        expect(screen.queryByTestId("conversation-control-avatar-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
    });

    it("falls back to initials when the assistant photo request fails", async () => {
        const fetchStub = stubAvatarFetch(() => ({ status: 500, bytes: "boom" }));
        await render(
            renderStrip({
                owner: "ai",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "rose",
            }),
        );

        await waitFor(() => expect(fetchStub.calls).toHaveLength(1));
        expect(screen.queryByTestId("conversation-control-avatar-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
    });

    it("loads the new assistant photo when the version changes", async () => {
        const fetchStub = stubAvatarFetch();
        const view = await render(
            renderStrip({
                owner: "ai",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "teal",
            }),
        );
        const first = await screen.findByTestId("conversation-control-avatar-image");
        expect(first.props.source).toEqual({ uri: "blob:avatar-1" });

        await view.rerender(
            stripElement({
                owner: "ai",
                agentAvatarVersion: "ver_2",
                agentAvatarBorderColor: "teal",
            }),
        );
        await waitFor(() => {
            const image = screen.getByTestId("conversation-control-avatar-image");
            expect(image.props.source).toEqual({ uri: "blob:avatar-2" });
        });
        expect(fetchStub.calls).toHaveLength(2);
        expect(fetchStub.calls[1]).toContain("v=ver_2");
    });

    it("keeps member initials and does not request the assistant photo when a member owns the conversation", async () => {
        const fetchStub = stubAvatarFetch();
        await render(
            renderStrip({
                owner: "human",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "teal",
            }),
        );

        const avatar = screen.getByTestId("conversation-control-avatar");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.popIdentityMembers,
        );
        expect(screen.queryByTestId("conversation-control-avatar-image")).toBeNull();
        expect(screen.getByText("BO")).toBeTruthy();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
    });
});
