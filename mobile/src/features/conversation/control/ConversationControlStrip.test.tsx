jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react-native";
import { Dimensions, StyleSheet } from "react-native";
import { clearAgentAvatarCache } from "@console/api/agentAvatars";
import { clearAvatarCache } from "@console/api/avatars";
import { setToken } from "@console/api/client";
import type { ConversationAbilities } from "@console/components/inbox/conversationData";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider, darkTokens } from "../../../theme";
import { installKeyboardMock } from "../../../ui/testMocks";
import { flattenedStyle, positiveBorderWidths } from "../../../ui/testStyles";
import {
    ConversationControlStrip,
    controlStripHeight,
    type ConversationControlStripModel,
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

function control(
    overrides: Partial<ConversationControlStripModel> = {},
): ConversationControlStripModel {
    return {
        orgId: "org_1",
        owner: "human",
        agentName: "Bia",
        actorName: "B Operator",
        departmentName: "Sales",
        memberLabel: null,
        abilities: WRITER,
        agentId: "agent_1",
        agentAvatarVersion: null,
        agentAvatarBorderColor: null,
        busy: false,
        actionError: null,
        handbackOpen: false,
        handbackBusy: false,
        takeover: jest.fn(),
        requestHandback: jest.fn(),
        closeHandback: jest.fn(),
        confirmHandback: jest.fn(),
        ...overrides,
    };
}

function stripElement(
    overrides: Partial<ConversationControlStripModel> = {},
): ReactElement {
    return (
        <ThemeProvider>
            <I18nProvider>
                <ConversationControlStrip control={control(overrides)} />
            </I18nProvider>
        </ThemeProvider>
    );
}

async function openSheet(): Promise<void> {
    await fireEvent.press(screen.getByTestId("conversation-control-open"));
    await screen.findByTestId("conversation-control-sheet");
}

const originalWindow = Dimensions.get("window");
const originalScreen = Dimensions.get("screen");

async function setWindow(
    width: number,
    height: number,
    fontScale = 1,
): Promise<void> {
    await act(async () => {
        Dimensions.set({
            window: { ...originalWindow, width, height, fontScale },
            screen: { ...originalScreen, width, height, fontScale },
        });
    });
}

beforeEach(async () => {
    setLocale("en-US");
    await setWindow(390, 844, 1);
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

afterEach(async () => {
    clearAvatarCache();
    clearAgentAvatarCache();
    setToken(null);
    await act(async () => {
        Dimensions.set({
            window: { ...originalWindow, fontScale: 1 },
            screen: { ...originalScreen, fontScale: 1 },
        });
    });
});

describe("ConversationControlStrip", () => {
    it("renders the human, ai, queue, closed, unassigned and personal situations in en-US", async () => {
        const cases: Array<{
            overrides: Partial<ConversationControlStripModel>;
            title: string;
            action: string | null;
            badge?: string;
            body?: string;
        }> = [
            {
                overrides: { owner: "human" },
                title: "You took over this conversation",
                action: "Hand back to AI",
                badge: "HUMAN MODE",
                body: "Bia paused",
            },
            {
                overrides: { owner: "ai" },
                title: "Bia is leading the conversation",
                action: "Take over now",
                badge: "AI ACTIVE",
                body: "Take over the conversation to reply as a human attendant.",
            },
            {
                overrides: { owner: "queue" },
                title: "Waiting for an attendant in the department",
                action: "Take over now",
                badge: "IN QUEUE",
                body: "Bia transferred to Sales",
            },
            {
                overrides: { owner: "closed" },
                title: "Conversation closed",
                action: null,
                badge: "CLOSED",
            },
            {
                overrides: { owner: "ai", agentId: null, agentName: "" },
                title: "No assistant",
                action: "Take over now",
                badge: "UNASSIGNED",
            },
            {
                overrides: {
                    owner: "ai",
                    agentId: null,
                    agentName: "",
                    memberLabel: translate("inbox.memberWhatsapp", { name: "Alice Prado" }),
                },
                title: "Alice Prado's WhatsApp",
                action: "Take over now",
            },
        ];
        for (const entry of cases) {
            const view = await render(stripElement(entry.overrides));
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                entry.title,
            );
            if (entry.action === null) {
                expect(screen.queryByTestId("conversation-control-takeover")).toBeNull();
                expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
            } else {
                const actionTestID =
                    entry.overrides.owner === "human"
                        ? "conversation-control-handback"
                        : "conversation-control-takeover";
                expect(screen.getByTestId(actionTestID).props.accessibilityLabel).toBe(
                    entry.action,
                );
            }
            await openSheet();
            if (entry.badge !== undefined) {
                expect(
                    within(screen.getByTestId("conversation-control-badge")).getByText(
                        entry.badge,
                    ),
                ).toBeTruthy();
            }
            if (entry.body !== undefined) {
                expect(screen.getByTestId("conversation-control-body").props.children).toBe(
                    entry.body,
                );
            }
            await view.unmount();
        }
    });

    it("renders every R5 situation in pt-BR", async () => {
        setLocale("pt-BR");
        const cases: Array<{
            overrides: Partial<ConversationControlStripModel>;
            title: string;
            action: string | null;
            badge?: string;
            body?: string;
        }> = [
            {
                overrides: { owner: "human" },
                title: translate("conversation.stripHumanTitle"),
                action: translate("conversation.stripHumanAction"),
                badge: translate("conversation.stripHumanBadge"),
                body: translate("conversation.stripHumanBody", { agent: "Bia" }),
            },
            {
                overrides: { owner: "ai" },
                title: translate("conversation.stripAiTitle", { agent: "Bia" }),
                action: translate("conversation.stripAiAction"),
                badge: translate("conversation.stripAiBadge"),
                body: translate("conversation.stripAiBody"),
            },
            {
                overrides: { owner: "queue" },
                title: translate("conversation.stripQueuedTitle"),
                action: translate("conversation.stripQueuedAction"),
                badge: translate("conversation.stripQueuedBadge"),
                body: translate("conversation.stripQueuedBody", {
                    agent: "Bia",
                    department: "Sales",
                }),
            },
            {
                overrides: { owner: "closed" },
                title: translate("conversation.conversationClosed"),
                action: null,
                badge: translate("inbox.ownerClosedTag"),
            },
            {
                overrides: { owner: "ai", agentId: null, agentName: "" },
                title: translate("inbox.noAssistant"),
                action: translate("conversation.stripAiAction"),
                badge: translate("inbox.ownerUnassigned"),
            },
            {
                overrides: {
                    owner: "ai",
                    agentId: null,
                    agentName: "",
                    memberLabel: translate("inbox.memberWhatsapp", { name: "Alice Prado" }),
                },
                title: translate("inbox.memberWhatsapp", { name: "Alice Prado" }),
                action: translate("conversation.stripAiAction"),
            },
            {
                overrides: {
                    owner: "human",
                    agentId: null,
                    agentName: "",
                    memberLabel: translate("inbox.memberWhatsapp", { name: "Alice Prado" }),
                },
                title: translate("inbox.memberWhatsapp", { name: "Alice Prado" }),
                action: null,
            },
        ];
        for (const entry of cases) {
            const view = await render(stripElement(entry.overrides));
            expect(screen.getByTestId("conversation-control-title").props.children).toBe(
                entry.title,
            );
            if (entry.action === null) {
                expect(screen.queryByTestId("conversation-control-takeover")).toBeNull();
                expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
            } else {
                const actionTestID =
                    entry.overrides.owner === "human"
                        ? "conversation-control-handback"
                        : "conversation-control-takeover";
                expect(screen.getByTestId(actionTestID).props.accessibilityLabel).toBe(
                    entry.action,
                );
            }
            await openSheet();
            if (entry.badge !== undefined) {
                expect(
                    within(screen.getByTestId("conversation-control-badge")).getByText(
                        entry.badge,
                    ),
                ).toBeTruthy();
            }
            if (entry.body !== undefined) {
                expect(screen.getByTestId("conversation-control-body").props.children).toBe(
                    entry.body,
                );
            }
            await view.unmount();
        }
    });

    it("keeps the strip at 36 px and grows up to 52 px with a large system font", async () => {
        await render(stripElement());
        const strip = screen.getByTestId("conversation-control-strip");
        const style = flattenedStyle(strip.props.style);
        expect(style.height).toBe(36);
        expect(style.height).toBeLessThanOrEqual(39);
        expect(style.backgroundColor).toBe(darkTokens.popSurfaceCard);
        expect(positiveBorderWidths(strip.props.style)).toEqual([]);

        await setWindow(390, 844, 1.5);
        expect(flattenedStyle(screen.getByTestId("conversation-control-strip").props.style).height).toBe(52);
        expect(
            flattenedStyle(screen.getByTestId("conversation-control-strip").props.style).height,
        ).toBeLessThanOrEqual(52);
        await setWindow(390, 844, 2.5);
        expect(flattenedStyle(screen.getByTestId("conversation-control-strip").props.style).height).toBe(52);

        expect(controlStripHeight(1)).toBe(36);
        expect(controlStripHeight(1.3)).toBe(47);
        expect(controlStripHeight(1.5)).toBe(52);
        expect(controlStripHeight(3)).toBe(52);
        expect(controlStripHeight(Number.POSITIVE_INFINITY)).toBe(36);
    });

    it("gives the text and action full-height targets of at least 44 px", async () => {
        await render(stripElement({ owner: "ai" }));
        const open = screen.getByTestId("conversation-control-open");
        const openStyle = flattenedStyle(open.props.style);
        expect(openStyle.height).toBe(44);
        expect(openStyle.marginVertical).toBe(-4);
        expect(open.props.accessibilityLabel).toBe("View service details");
        const action = screen.getByTestId("conversation-control-takeover");
        const actionStyle = flattenedStyle(action.props.style);
        expect(actionStyle.minWidth).toBe(44);
        expect(actionStyle.height).toBe(44);
        expect(actionStyle.marginVertical).toBe(-4);
        expect(flattenedStyle(screen.getByTestId("conversation-control-dot").props.style))
            .toMatchObject({ width: 8, height: 8, backgroundColor: darkTokens.popInfoStrong });
        const actionText = screen.getByText("Take over now");
        expect(flattenedStyle(actionText.props.style).color).toBe(darkTokens.pophAccentInk);
    });

    it("opens the detail sheet with avatar 40, badge, title, body and a 44 px action button", async () => {
        await render(stripElement({ owner: "ai" }));
        await openSheet();
        expect(screen.getByTestId("conversation-control-sheet-title").props.children).toBe(
            "Bia is leading the conversation",
        );
        expect(flattenedStyle(screen.getByTestId("conversation-control-sheet-title").props.style))
            .toMatchObject({ fontSize: 18, lineHeight: 21 });
        expect(flattenedStyle(screen.getByTestId("conversation-control-body").props.style))
            .toMatchObject({ fontSize: 13, lineHeight: 19 });
        expect(flattenedStyle(screen.getByTestId("conversation-control-avatar").props.style))
            .toMatchObject({ width: 40, height: 40 });
        const action = screen.getByTestId("conversation-control-sheet-action");
        expect(action.props.accessibilityLabel).toBe("Take over now");
        expect(flattenedStyle(action.props.style).minHeight).toBeGreaterThanOrEqual(44);
    });

    it("calls takeover once from the strip and blocks repeats while busy", async () => {
        const takeover = jest.fn();
        const view = await render(stripElement({ owner: "ai", takeover }));
        const button = screen.getByTestId("conversation-control-takeover");
        await fireEvent.press(button);
        expect(takeover).toHaveBeenCalledTimes(1);
        await view.unmount();

        const busyTakeover = jest.fn();
        await render(stripElement({ owner: "ai", busy: true, takeover: busyTakeover }));
        const busyButton = screen.getByTestId("conversation-control-takeover");
        expect(busyButton.props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        expect(screen.getByTestId("conversation-control-takeover-spinner")).toBeTruthy();
        await fireEvent.press(busyButton);
        expect(busyTakeover).not.toHaveBeenCalled();
    });

    it("calls takeover once from the modal, shows loading and closes after success", async () => {
        const takeover = jest.fn();
        const view = await render(stripElement({ owner: "ai", takeover }));
        await openSheet();
        await fireEvent.press(screen.getByTestId("conversation-control-sheet-action"));
        expect(takeover).toHaveBeenCalledTimes(1);
        await view.rerender(
            <ThemeProvider>
                <I18nProvider>
                    <ConversationControlStrip control={control({ owner: "ai", busy: true, takeover })} />
                </I18nProvider>
            </ThemeProvider>,
        );
        const busyAction = screen.getByTestId("conversation-control-sheet-action");
        expect(busyAction.props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.press(busyAction);
        expect(takeover).toHaveBeenCalledTimes(1);
        await view.rerender(
            <ThemeProvider>
                <I18nProvider>
                    <ConversationControlStrip control={control({ owner: "human", busy: false, takeover })} />
                </I18nProvider>
            </ThemeProvider>,
        );
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-control-sheet")).toBeNull(),
        );
    });

    it("asks confirmation from the strip and closes the modal before handback from the modal", async () => {
        const requestHandback = jest.fn();
        const view = await render(stripElement({ owner: "human", requestHandback }));
        await fireEvent.press(screen.getByTestId("conversation-control-handback"));
        expect(requestHandback).toHaveBeenCalledTimes(1);

        await openSheet();
        await fireEvent.press(screen.getByTestId("conversation-control-sheet-action"));
        expect(requestHandback).toHaveBeenCalledTimes(2);
        await waitFor(() =>
            expect(screen.queryByTestId("conversation-control-sheet")).toBeNull(),
        );
        await view.unmount();
    });

    it("shows the handback confirmation sheet and calls confirm once", async () => {
        const confirmHandback = jest.fn();
        const closeHandback = jest.fn();
        const view = await render(
            stripElement({ owner: "human", handbackOpen: true, confirmHandback, closeHandback }),
        );
        await screen.findByTestId("conversation-handback-sheet");
        expect(screen.getByText("Hand back to the assistant")).toBeTruthy();
        expect(
            screen.getByText(
                "The AI assistant replies to the next customer messages again.",
            ),
        ).toBeTruthy();
        await fireEvent.press(screen.getByTestId("conversation-handback-confirm"));
        expect(confirmHandback).toHaveBeenCalledTimes(1);
        expect(closeHandback).not.toHaveBeenCalled();
        await view.unmount();

        await render(
            stripElement({
                owner: "human",
                handbackOpen: true,
                handbackBusy: true,
                confirmHandback,
                closeHandback,
            }),
        );
        await screen.findByTestId("conversation-handback-sheet");
        expect(
            screen.getByTestId("conversation-handback-cancel").props.accessibilityState,
        ).toMatchObject({ disabled: true });
        expect(
            screen.getByTestId("conversation-handback-confirm").props.accessibilityState,
        ).toMatchObject({ disabled: true, busy: true });
    });

    it("replaces the strip text with a danger message on failure and shows the detail in the modal", async () => {
        await render(
            stripElement({
                owner: "ai",
                actionError: "The action did not complete. Try again.",
            }),
        );
        expect(screen.queryByTestId("conversation-control-title")).toBeNull();
        const error = screen.getByTestId("conversation-control-error");
        expect(error.props.children).toBe("The action did not complete. Try again.");
        expect(flattenedStyle(error.props.style).color).toBe(darkTokens.popDanger);
        expect(error.props.role).toBe("alert");
        await openSheet();
        expect(screen.getByTestId("conversation-control-sheet-error").props.children).toBe(
            "The action did not complete. Try again.",
        );
    });

    it("hides actions for a read-only viewer and for handback without an assistant", async () => {
        const viewer = await render(stripElement({ owner: "ai", abilities: VIEWER }));
        expect(screen.queryByTestId("conversation-control-takeover")).toBeNull();
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
        await viewer.unmount();

        await render(stripElement({ owner: "human", agentId: null, agentName: "" }));
        expect(screen.queryByTestId("conversation-control-handback")).toBeNull();
    });

    it("shows queue without an assistant with the no-assistant label and department detail", async () => {
        await render(
            stripElement({ owner: "queue", agentId: null, agentName: "", departmentName: "" }),
        );
        expect(screen.getByTestId("conversation-control-title").props.children).toBe(
            "No assistant",
        );
        await openSheet();
        expect(screen.getByTestId("conversation-control-body").props.children).toBe(
            "No assistant · All departments",
        );
        expect(screen.queryByTestId("conversation-control-avatar")).toBeNull();
    });

    it("shows the closed detail title in the modal without actions", async () => {
        await render(stripElement({ owner: "closed" }));
        await openSheet();
        expect(screen.getByTestId("conversation-control-sheet-title").props.children).toBe(
            "Conversation closed · Reopen to hand back to the AI or reply",
        );
        expect(
            within(screen.getByTestId("conversation-control-badge")).getByText("CLOSED"),
        ).toBeTruthy();
        expect(screen.queryByTestId("conversation-control-sheet-action")).toBeNull();
    });

    it("hides the strip on a compact keyboard layout and shows it again when closed", async () => {
        const keyboard = installKeyboardMock();
        try {
            await setWindow(390, 844, 1);
            await render(stripElement());
            expect(screen.getByTestId("conversation-control-strip")).toBeTruthy();
            await act(async () => keyboard.emit("keyboardWillShow", 444));
            expect(screen.queryByTestId("conversation-control-strip")).toBeNull();
            expect(screen.queryByTestId("conversation-control-open")).toBeNull();
            await act(async () => keyboard.emit("keyboardWillShow", 200));
            expect(screen.getByTestId("conversation-control-strip")).toBeTruthy();
            await act(async () => keyboard.emit("keyboardWillShow", 0));
            expect(screen.getByTestId("conversation-control-strip")).toBeTruthy();
        } finally {
            keyboard.restore();
        }
    });
});

describe("ConversationControlStrip assistant avatars", () => {
    it("shows the assistant photo with the chosen ring when the assistant leads the conversation", async () => {
        const fetchStub = stubAvatarFetch();
        await render(
            stripElement({
                owner: "ai",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "emerald",
            }),
        );
        await openSheet();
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
            stripElement({
                owner: "queue",
                agentAvatarVersion: null,
                agentAvatarBorderColor: "purple",
            }),
        );
        await openSheet();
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
            stripElement({
                owner: "ai",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "rose",
            }),
        );
        await openSheet();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(1));
        expect(screen.queryByTestId("conversation-control-avatar-image")).toBeNull();
        expect(screen.getByText("B")).toBeTruthy();
    });

    it("loads the new assistant photo when the version changes", async () => {
        const fetchStub = stubAvatarFetch();
        const view = await render(
            stripElement({
                owner: "ai",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "teal",
            }),
        );
        await openSheet();
        const first = await screen.findByTestId("conversation-control-avatar-image");
        expect(first.props.source).toEqual({ uri: "blob:avatar-1" });

        await view.rerender(
            <ThemeProvider>
                <I18nProvider>
                    <ConversationControlStrip
                        control={control({
                            owner: "ai",
                            agentAvatarVersion: "ver_2",
                            agentAvatarBorderColor: "teal",
                        })}
                    />
                </I18nProvider>
            </ThemeProvider>,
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
            stripElement({
                owner: "human",
                agentAvatarVersion: "ver_1",
                agentAvatarBorderColor: "teal",
            }),
        );
        await openSheet();
        const avatar = screen.getByTestId("conversation-control-avatar");
        expect(StyleSheet.flatten(avatar.props.style).borderColor).toBe(
            darkTokens.popIdentityMembers,
        );
        expect(screen.queryByTestId("conversation-control-avatar-image")).toBeNull();
        expect(screen.getByText("BO")).toBeTruthy();
        await waitFor(() => expect(fetchStub.calls).toHaveLength(0));
    });
});
