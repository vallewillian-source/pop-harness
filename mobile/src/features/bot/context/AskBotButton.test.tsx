jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
const mockPush = jest.fn();
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: mockPush }),
}));
jest.mock("@console/api/assistant", () => ({
    createThread: jest.fn(),
}));
jest.mock("../../../session", () => ({
    useSession: () => ({ level: "write" }),
}));

import type { ReactElement } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { createThread } from "@console/api/assistant";
import type { InboxConversation } from "@console/api/inbox";
import {
    lastThreadByOrg,
    resetAssistantThreadMemory,
} from "@console/components/assistant/threadMemory";
import "../../../ui/testMocks";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { AskBotButton } from "../../conversation/header/AskBotButton";
import {
    conversationBotContext,
    peekPendingBotContext,
    resetPendingBotContexts,
} from "./botContext";

const mockCreateThread = createThread as unknown as jest.Mock;

function conversation(): InboxConversation {
    return {
        id: "conv_1",
        org_id: "org_1",
        agent_id: null,
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: null,
        summary: null,
        target_department_id: null,
        assignee_id: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        last_message_at: 1,
    };
}

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

beforeEach(() => {
    setLocale("en-US");
    resetAssistantThreadMemory();
    resetPendingBotContexts();
    mockPush.mockReset();
    mockCreateThread.mockReset();
});

describe("AskBotButton", () => {
    it("creates a thread, stores the conversation context and opens the bot thread", async () => {
        mockCreateThread.mockResolvedValue({ id: "t9" });
        await wrap(<AskBotButton orgId="org_1" conversation={conversation()} />);
        const button = screen.getByTestId("conversation-ask-bot");
        expect(button.props.accessibilityLabel).toBe(
            translate("bot.askPopBot", { bot: translate("assistant.headerTitle") }),
        );
        await fireEvent.press(button);
        await waitFor(() => expect(mockCreateThread).toHaveBeenCalledWith("org_1"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/bot/t9");
        expect(lastThreadByOrg.get("org_1")).toBe("t9");
        expect(peekPendingBotContext("t9")).toBe(
            conversationBotContext("conv_1", "write"),
        );
    });

    it("blocks repeated presses while the thread is being created", async () => {
        let resolveCreate: (value: unknown) => void = () => undefined;
        mockCreateThread.mockReturnValue(
            new Promise((resolve) => {
                resolveCreate = resolve;
            }),
        );
        await wrap(<AskBotButton orgId="org_1" conversation={conversation()} />);
        const button = screen.getByTestId("conversation-ask-bot");
        await fireEvent.press(button);
        expect(mockCreateThread).toHaveBeenCalledTimes(1);
        expect(screen.getByTestId("conversation-ask-bot").props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.press(screen.getByTestId("conversation-ask-bot"));
        expect(mockCreateThread).toHaveBeenCalledTimes(1);
        resolveCreate({ id: "t10" });
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/bot/t10"),
        );
    });

    it("shows an alert and does not navigate when the thread cannot be created", async () => {
        mockCreateThread.mockRejectedValue(new Error("offline"));
        await wrap(<AskBotButton orgId="org_1" conversation={conversation()} />);
        await fireEvent.press(screen.getByTestId("conversation-ask-bot"));
        await waitFor(() =>
            expect(screen.getByTestId("conversation-ask-bot-error")).toBeTruthy(),
        );
        expect(screen.getByText(translate("assistant.error"))).toBeTruthy();
        expect(mockPush).not.toHaveBeenCalled();
        expect(peekPendingBotContext("t9")).toBeNull();
    });
});
