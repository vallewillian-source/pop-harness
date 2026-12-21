jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import type { ConversationAbilities } from "@console/components/inbox/conversationData";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import {
    ConversationControlStrip,
    type ConversationControlStripProps,
} from "./ConversationControlStrip";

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

function renderStrip(overrides: Partial<ConversationControlStripProps> = {}): ReactElement {
    const props: ConversationControlStripProps = {
        owner: "human",
        agentName: "Bia",
        actorName: "B Operator",
        departmentName: "Sales",
        abilities: WRITER,
        busy: false,
        onTakeover: jest.fn(),
        onHandback: jest.fn(),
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

beforeEach(() => {
    setLocale("en-US");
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
