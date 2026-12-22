jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: jest.fn() }),
}));
jest.mock("../../../session", () => ({
    useSession: () => ({ level: "write" }),
}));

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { Dimensions } from "react-native";
import type { InboxConversation } from "@console/api/inbox";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { installKeyboardMock } from "../../../ui/testMocks";
import { ThemeProvider } from "../../../theme";
import { ConversationHeader } from "./ConversationHeader";
import { ownerStatusKey } from "./conversationLabels";

function conversation(overrides: Partial<InboxConversation> = {}): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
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

async function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
});

describe("ConversationHeader", () => {
    it("shows the contact name, channel, owner status and actions", async () => {
        const onBack = jest.fn();
        const onOpenDetails = jest.fn();
        await wrap(
            <ConversationHeader
                orgId="org_1"
                conversation={conversation()}
                channelLabel="WhatsApp"
                owner="ai"
                onBack={onBack}
                onOpenDetails={onOpenDetails}
            />,
        );

        expect(screen.getByTestId("conversation-header-name").props.children).toBe("Ana Paula");
        expect(screen.getByTestId("conversation-header-status").props.children).toBe("With AI");
        expect(screen.getByTestId("conversation-header-channel").props.children).toBe("WhatsApp");
        expect(screen.getByTestId("conversation-details-link").props.accessibilityRole).toBe("link");
        expect(screen.getByTestId("conversation-details-link").props.accessibilityLabel).toBe(
            "Details",
        );

        await fireEvent.press(screen.getByTestId("conversation-header-back"));
        expect(onBack).toHaveBeenCalledTimes(1);
        await fireEvent.press(screen.getByTestId("conversation-details-link"));
        expect(onOpenDetails).toHaveBeenCalledTimes(1);
    });

    it("maps every owner state to its status label", async () => {
        expect(ownerStatusKey("queue")).toBe("inbox.statusQueued");
        expect(ownerStatusKey("human")).toBe("inbox.statusAssigned");
        expect(ownerStatusKey("ai")).toBe("inbox.statusWithAgent");
        expect(ownerStatusKey("closed")).toBe("inbox.statusClosed");
        for (const owner of ["queue", "human", "ai", "closed"] as const) {
            const view = await wrap(
                <ConversationHeader
                    orgId="org_1"
                    conversation={conversation()}
                    channelLabel="WhatsApp"
                    owner={owner}
                    onBack={jest.fn()}
                    onOpenDetails={jest.fn()}
                />,
            );
            const expected = {
                queue: "In queue",
                human: "In service",
                ai: "With AI",
                closed: "Closed",
            }[owner];
            expect(screen.getByTestId("conversation-header-status").props.children).toBe(
                expected,
            );
            await view.unmount();
        }
    });

    it("falls back to the formatted phone when the contact has no name", async () => {
        await wrap(
            <ConversationHeader
                orgId="org_1"
                conversation={conversation({ client_name: null })}
                channelLabel="WhatsApp"
                owner="queue"
                onBack={jest.fn()}
                onOpenDetails={jest.fn()}
            />,
        );
        expect(screen.getByTestId("conversation-header-name").props.children).toBe(
            "+55 (11) 99999-0000",
        );
    });

    it("shows the ask assistant action in the assistant slot", async () => {
        await wrap(
            <ConversationHeader
                orgId="org_1"
                conversation={conversation()}
                channelLabel="WhatsApp"
                owner="ai"
                onBack={jest.fn()}
                onOpenDetails={jest.fn()}
            />,
        );
        const ask = screen.getByTestId("conversation-ask-bot");
        expect(ask.props.accessibilityLabel).toBe(
            translate("bot.askPopBot", { bot: translate("assistant.headerTitle") }),
        );
    });

    it("hides on a compact keyboard layout and returns when the keyboard closes", async () => {
        const keyboard = installKeyboardMock();
        const original = Dimensions.get("window");
        await act(async () => {
            Dimensions.set({ window: { ...original, width: 360, height: 640 }, screen: { ...original, width: 360, height: 640 } });
        });
        try {
            await wrap(
                <ConversationHeader
                    orgId="org_1"
                    conversation={conversation()}
                    channelLabel="WhatsApp"
                    owner="ai"
                    onBack={jest.fn()}
                    onOpenDetails={jest.fn()}
                />,
            );
            expect(screen.getByTestId("conversation-header")).toBeTruthy();
            await act(async () => keyboard.emit("keyboardWillShow", 275));
            expect(screen.queryByTestId("conversation-header")).toBeNull();
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            expect(screen.getByTestId("conversation-header")).toBeTruthy();
        } finally {
            keyboard.restore();
            await act(async () => {
                Dimensions.set({ window: original, screen: original });
            });
        }
    });
});
