jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: jest.fn() }),
}));

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { Dimensions } from "react-native";
import type { InboxConversation } from "@console/api/inbox";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { installKeyboardMock } from "../../../ui/testMocks";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import { darkTokens, ThemeProvider } from "../../../theme";
import { ConversationHeader } from "./ConversationHeader";
import { ownerStatusKey } from "./conversationLabels";

function conversation(
    overrides: Partial<InboxConversation> & { personal?: boolean } = {},
): InboxConversation & { personal?: boolean } {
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
    it("shows the contact name, channel, owner status and the details icon without text", async () => {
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
        expect(screen.queryByText("Details")).toBeNull();
        expect(screen.queryByTestId("conversation-ask-bot")).toBeNull();

        const back = screen.getByTestId("conversation-header-back");
        expect(back.props.accessibilityLabel).toBe(translate("conversation.backToInbox"));
        expect(flattenedStyle(back.props.style).width).toBe(44);
        expect(flattenedStyle(back.props.style).height).toBe(44);
        const details = screen.getByTestId("conversation-details-link");
        expect(flattenedStyle(details.props.style).width).toBe(44);
        expect(flattenedStyle(details.props.style).height).toBe(44);

        await fireEvent.press(back);
        expect(onBack).toHaveBeenCalledTimes(1);
        await fireEvent.press(details);
        expect(onOpenDetails).toHaveBeenCalledTimes(1);
    });

    it("uses the compact header layout, titleSm and channel before status", async () => {
        await wrap(
            <ConversationHeader
                orgId="org_1"
                conversation={conversation()}
                channelLabel="WhatsApp"
                owner="human"
                onBack={jest.fn()}
                onOpenDetails={jest.fn()}
            />,
        );

        const header = screen.getByTestId("conversation-header");
        const headerStyle = flattenedStyle(header.props.style);
        expect(headerStyle.backgroundColor).toBe(darkTokens.popSurfacePanel);
        expect(headerStyle.minHeight).toBe(56);
        expect(positiveBorderWidths(header.props.style)).toEqual([]);

        const name = screen.getByTestId("conversation-header-name");
        expect(name.props.numberOfLines).toBe(1);
        expect(name.props.ellipsizeMode).toBe("tail");
        const nameStyle = flattenedStyle(name.props.style);
        expect(nameStyle.fontSize).toBe(15);
        expect(nameStyle.lineHeight).toBe(20);
        expect(nameStyle.fontWeight).toBe("600");

        const avatar = screen.getByTestId("conversation-header-avatar");
        expect(flattenedStyle(avatar.props.style).width).toBe(36);
        expect(flattenedStyle(avatar.props.style).height).toBe(36);

        const channel = screen.getByTestId("conversation-header-channel");
        const status = screen.getByTestId("conversation-header-status");
        expect(flattenedStyle(channel.props.style).flexShrink).toBe(1);
        expect(flattenedStyle(status.props.style).flexShrink).toBe(0);
        expect(flattenedStyle(channel.props.style).lineHeight).toBe(16);
        expect(flattenedStyle(status.props.style).lineHeight).toBe(16);
        expect(flattenedStyle(screen.getByTestId("conversation-header-meta").props.style).flexWrap).toBeUndefined();
        const tree = JSON.stringify(screen.toJSON());
        expect(tree.indexOf("conversation-header-channel")).toBeLessThan(
            tree.indexOf("conversation-header-status"),
        );
    });

    it("keeps an 80-character name on one line with the whole status in a 320px header", async () => {
        const original = Dimensions.get("window");
        await act(async () => {
            Dimensions.set({
                window: { ...original, width: 320, height: 640 },
                screen: { ...original, width: 320, height: 640 },
            });
        });
        try {
            const longName = "A".repeat(80);
            await wrap(
                <ConversationHeader
                    orgId="org_1"
                    conversation={conversation({ client_name: longName })}
                    channelLabel={translate("inbox.channelWhatsapp")}
                    owner="human"
                    onBack={jest.fn()}
                    onOpenDetails={jest.fn()}
                />,
            );
            const name = screen.getByTestId("conversation-header-name");
            expect(name.props.children).toBe(longName);
            expect(name.props.numberOfLines).toBe(1);
            expect(screen.getByTestId("conversation-header-status").props.children).toBe(
                "In service",
            );
            expect(screen.getByTestId("conversation-header-channel").props.children).toBe(
                "WhatsApp",
            );
            expect(
                flattenedStyle(screen.getByTestId("conversation-header-channel").props.style)
                    .flexShrink,
            ).toBe(1);
            expect(
                flattenedStyle(screen.getByTestId("conversation-header-status").props.style)
                    .flexShrink,
            ).toBe(0);
        } finally {
            await act(async () => {
                Dimensions.set({ window: original, screen: original });
            });
        }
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

    it("keeps the header visible with the keyboard open on a compact layout", async () => {
        const keyboard = installKeyboardMock();
        const original = Dimensions.get("window");
        await act(async () => {
            Dimensions.set({
                window: { ...original, width: 360, height: 640 },
                screen: { ...original, width: 360, height: 640 },
            });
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
            expect(screen.getByTestId("conversation-header")).toBeTruthy();
            expect(screen.getByTestId("conversation-header-name").props.children).toBe(
                "Ana Paula",
            );
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            expect(screen.getByTestId("conversation-header")).toBeTruthy();
        } finally {
            keyboard.restore();
            await act(async () => {
                Dimensions.set({ window: original, screen: original });
            });
        }
    });

    it("uses the Portuguese accessible label for details", async () => {
        setLocale("pt-BR");
        await wrap(
            <ConversationHeader
                orgId="org_1"
                conversation={conversation()}
                channelLabel={translate("inbox.channelWhatsapp")}
                owner="ai"
                onBack={jest.fn()}
                onOpenDetails={jest.fn()}
            />,
        );
        expect(screen.getByTestId("conversation-details-link").props.accessibilityLabel).toBe(
            "Detalhes",
        );
        expect(screen.queryByText("Detalhes")).toBeNull();
    });

    it("shows the Personal tag on the avatar for personal conversations only", async () => {
        const company = await wrap(
            <ConversationHeader
                orgId="org_1"
                conversation={conversation()}
                channelLabel="WhatsApp"
                owner="human"
                onBack={jest.fn()}
                onOpenDetails={jest.fn()}
            />,
        );
        expect(screen.queryByTestId("conversation-personal-tag")).toBeNull();
        await company.unmount();

        await wrap(
            <ConversationHeader
                orgId="org_1"
                conversation={conversation({ personal: true })}
                channelLabel="WhatsApp"
                owner="human"
                onBack={jest.fn()}
                onOpenDetails={jest.fn()}
            />,
        );
        const tag = screen.getByTestId("conversation-personal-tag");
        expect(tag.props.accessibilityLabel).toBe(translate("activeContact.personalTagAria"));
        expect(screen.getByText(translate("activeContact.personalTag"))).toBeTruthy();
    });
});
