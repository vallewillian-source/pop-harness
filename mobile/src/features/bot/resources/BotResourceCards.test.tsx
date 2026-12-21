jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import type { AssistantResource } from "@console/api/assistant";
import { I18nProvider, setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { BotResourceCard } from "./BotResourceCard";
import { BotResourceList } from "./BotResourceList";

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

const conversation: AssistantResource = {
    kind: "conversation",
    ref: "conv_1",
    title: "Customer Maria",
    subtitle: "open · whatsapp",
    meta: "2m",
};

const agent: AssistantResource = {
    kind: "agent",
    ref: "agent_1",
    title: "Support Agent",
    subtitle: "active · model",
};

beforeEach(() => {
    setLocale("en-US");
});

describe("BotResourceCard", () => {
    it("opens a conversation resource with its reference", async () => {
        const onOpenConversation = jest.fn();
        await wrap(
            <BotResourceCard
                resource={conversation}
                onOpenConversation={onOpenConversation}
            />,
        );
        expect(screen.getByText("Customer Maria")).toBeTruthy();
        expect(screen.getByText("open · whatsapp")).toBeTruthy();
        expect(screen.getByText("2m")).toBeTruthy();
        const card = screen.getByTestId("bot-resource-conversation-conv_1");
        expect(card.props.accessibilityLabel).toBe("Open conversation Customer Maria");
        await fireEvent.press(card);
        expect(onOpenConversation).toHaveBeenCalledWith("conv_1");
    });

    it("renders only the title for resources that do not open a conversation", async () => {
        const onOpenConversation = jest.fn();
        await wrap(
            <BotResourceCard resource={agent} onOpenConversation={onOpenConversation} />,
        );
        expect(screen.getByText("Support Agent")).toBeTruthy();
        expect(screen.queryByText("active · model")).toBeNull();
        expect(
            screen.queryByRole("button", { name: "Support Agent" }),
        ).toBeNull();
        await fireEvent.press(screen.getByTestId("bot-resource-agent-agent_1"));
        expect(onOpenConversation).not.toHaveBeenCalled();
    });
});

describe("BotResourceList", () => {
    it("renders every resource and wires the conversation callback", async () => {
        const onOpenConversation = jest.fn();
        await wrap(
            <BotResourceList
                resources={[conversation, agent]}
                onOpenConversation={onOpenConversation}
            />,
        );
        expect(screen.getByText("Customer Maria")).toBeTruthy();
        expect(screen.getByText("Support Agent")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("bot-resource-conversation-conv_1"));
        expect(onOpenConversation).toHaveBeenCalledTimes(1);
        expect(onOpenConversation).toHaveBeenCalledWith("conv_1");
    });
});
