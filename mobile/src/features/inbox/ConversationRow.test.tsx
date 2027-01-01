jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("@console/hooks/useAvatarSource", () => ({
    useAvatarSource: jest.fn(() => null),
}));

import "../../ui/testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import type { InboxConversation } from "@console/api/inbox";
import { useAvatarSource } from "@console/hooks/useAvatarSource";
import { setLocale, translate } from "../../i18n";
import { controlBackground, darkTokens, lightTokens } from "../../theme";
import { flattenedStyle, positiveBorderWidths } from "../../ui/testStyles";
import { renderWithTheme } from "../../ui/testUtils";
import { ConversationRow } from "./ConversationRow";

const NOW = Date.UTC(2026, 11, 21, 15, 0, 0);

function conversation(
    overrides: Partial<InboxConversation> & { id: string; personal?: boolean },
): InboxConversation & { personal?: boolean } {
    return {
        org_id: "org_1",
        agent_id: "agent_1",
        channel: "whatsapp",
        status: "open",
        external_peer: "5511999990000",
        client_name: "Ana Paula",
        agent_name: "Bia",
        agent: { id: "agent_1", name: "Bia" },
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

beforeEach(() => {
    setLocale("en-US");
    (useAvatarSource as jest.Mock).mockReset();
    (useAvatarSource as jest.Mock).mockReturnValue(null);
});

describe("ConversationRow", () => {
    it("shows the queue row with waiting time, unread count, via number and department", async () => {
        const onPress = jest.fn();
        const item = conversation({
            id: "conv_queue",
            status: "transferred",
            owner_type: "queue",
            transferred_at: NOW - 5 * 60_000,
            last_message_at: NOW - 60_000,
            unread: 2,
        });
        await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={item}
                actorId="actor_1"
                actorName="Marina Souza"
                departmentName="Reception"
                now={NOW}
                viaNumber="+55 11 99900-0002"
                onPress={onPress}
            />,
        );
        expect(screen.getByTestId("conversation-name-conv_queue").props.children).toBe(
            "Ana Paula",
        );
        expect(screen.getByTestId("conversation-preview-conv_queue").props.children).toBe(
            "Hello there",
        );
        expect(screen.getByTestId("conversation-waiting-conv_queue")).toBeTruthy();
        expect(screen.getByText("5 min")).toBeTruthy();
        expect(screen.getByTestId("conversation-owner-conv_queue")).toBeTruthy();
        expect(screen.getByText("Waiting 5 min")).toBeTruthy();
        expect(screen.getByTestId("conversation-unread-conv_queue")).toBeTruthy();
        expect(screen.getByText("2")).toBeTruthy();
        expect(screen.getByText("via +55 11 99900-0002")).toBeTruthy();
        expect(screen.getByText("Reception")).toBeTruthy();
        expect(screen.getByText("WhatsApp")).toBeTruthy();
        expect(screen.getByTestId("conversation-avatar-conv_queue")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-row-conv_queue"));
        expect(onPress).toHaveBeenCalledWith(item);
    });

    it("shows AI preview author, owner chip and owner badge", async () => {
        await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={conversation({
                    id: "conv_ai",
                    unread: 1,
                    last_message: {
                        text: "How can I help?",
                        at: NOW - 30_000,
                        origin: "agent",
                        author_name: "Bia",
                    },
                })}
                actorId="actor_1"
                actorName="Marina Souza"
                now={NOW}
            />,
        );
        expect(screen.getByTestId("conversation-preview-conv_ai").props.children).toBe(
            "Bia: How can I help?",
        );
        expect(screen.getByText("With Bia (AI)")).toBeTruthy();
        expect(screen.getByTestId("conversation-owner-badge-conv_ai")).toBeTruthy();
        expect(screen.getByTestId("conversation-time-conv_ai")).toBeTruthy();
        expect(screen.getByTestId("conversation-unread-conv_ai")).toBeTruthy();
    });

    it("shows the human owner and the no-assistant member line", async () => {
        await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={conversation({
                    id: "conv_mine",
                    assignee_id: "actor_1",
                    assignee: { id: "actor_1", name: "Marina Souza" },
                    last_message: {
                        text: "I replied",
                        at: NOW - 60_000,
                        origin: "human",
                        author_name: "Marina Souza",
                    },
                })}
                actorId="actor_1"
                actorName="Marina Souza"
                now={NOW}
            />,
        );
        expect(screen.getByText("With you")).toBeTruthy();
        expect(screen.getByText("You: I replied")).toBeTruthy();

        await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={conversation({
                    id: "conv_member",
                    agent_id: null,
                    agent: null,
                    agent_name: null,
                    channel_owner_actor_id: "user:alice",
                    last_message: {
                        text: "How can I help?",
                        at: NOW - 30_000,
                        origin: "agent",
                        author_name: "Bia",
                    },
                })}
                actorId="actor_1"
                actorName="Marina Souza"
                now={NOW}
                people={[{ actorId: "user:alice", name: "Alice Prado" }]}
            />,
        );
        expect(screen.getByTestId("conversation-member-conv_member").props.children).toBe(
            "Alice Prado's WhatsApp",
        );
        expect(screen.getByTestId("conversation-preview-conv_member").props.children).toBe(
            "Alice Prado's WhatsApp: How can I help?",
        );
        expect(screen.queryByTestId("conversation-owner-badge-conv_member")).toBeNull();
    });

    it("uses an explicit member label override and shows device-authored previews", async () => {
        await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={conversation({
                    id: "conv_personal",
                    agent_id: "agent_1",
                    channel_owner_actor_id: "user:alex",
                    last_message: {
                        text: "Sent from the phone",
                        at: NOW - 30_000,
                        origin: "device",
                        author_name: null,
                    },
                })}
                actorId="actor_1"
                actorName="Marina Souza"
                now={NOW}
                memberLabel="WhatsApp of Alex Rivera"
            />,
        );
        expect(screen.getByTestId("conversation-member-conv_personal").props.children).toBe(
            "WhatsApp of Alex Rivera",
        );
        expect(screen.getByTestId("conversation-preview-conv_personal").props.children).toBe(
            "Via device: Sent from the phone",
        );
    });

    it("shows the closed owner line and the contact avatar image from the platform source", async () => {
        (useAvatarSource as jest.Mock).mockReturnValue("blob:avatar-1");
        await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={conversation({
                    id: "conv_closed",
                    status: "closed",
                    closed_by_name: "Marina Souza",
                    avatar_version: "v1",
                })}
                actorId="actor_1"
                actorName="Marina Souza"
                now={NOW}
            />,
        );
        expect(screen.getByText("Closed · Marina Souza")).toBeTruthy();
        expect(screen.getByTestId("conversation-avatar-conv_closed-image")).toBeTruthy();
    });

    it("shows the Personal tag under the avatar only for personal conversations", async () => {
        const company = await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={conversation({ id: "conv_company" })}
                actorId="actor_1"
                actorName="Marina Souza"
                now={NOW}
            />,
        );
        expect(screen.queryByTestId("conversation-personal-conv_company")).toBeNull();
        await company.unmount();

        await renderWithTheme(
            <ConversationRow
                orgId="org_1"
                conversation={conversation({ id: "conv_personal", personal: true })}
                actorId="actor_1"
                actorName="Marina Souza"
                now={NOW}
            />,
        );
        const tag = screen.getByTestId("conversation-personal-conv_personal");
        expect(tag.props.accessibilityLabel).toBe(translate("activeContact.personalTagAria"));
        expect(screen.getByText(translate("activeContact.personalTag"))).toBeTruthy();
    });

    it.each([
        ["dark", darkTokens],
        ["light", lightTokens],
    ] as const)(
        "renders borderless cards with an unread fill and a card-plane owner badge (%s)",
        async (mode, tokens) => {
            await renderWithTheme(
                <>
                    <ConversationRow
                        orgId="org_1"
                        conversation={conversation({ id: "conv_read", unread: 0 })}
                        actorId="actor_1"
                        actorName="Marina Souza"
                        now={NOW}
                    />
                    <ConversationRow
                        orgId="org_1"
                        conversation={conversation({ id: "conv_unread", unread: 3 })}
                        actorId="actor_1"
                        actorName="Marina Souza"
                        now={NOW}
                    />
                </>,
                mode,
            );
            const read = screen.getByTestId("conversation-row-conv_read");
            const unread = screen.getByTestId("conversation-row-conv_unread");
            for (const node of [
                read,
                unread,
                screen.getByTestId("conversation-owner-badge-conv_read"),
            ]) {
                expect(positiveBorderWidths(node.props.style)).toEqual([]);
            }
            expect(flattenedStyle(read.props.style).backgroundColor).toBe(tokens.popSurfaceCard);
            expect(flattenedStyle(unread.props.style).backgroundColor).toBe(
                tokens.popSurfaceHover,
            );
            expect(
                flattenedStyle(screen.getByTestId("conversation-owner-badge-conv_read").props.style)
                    .backgroundColor,
            ).toBe(controlBackground("card", mode, "rest"));
        },
    );
});
