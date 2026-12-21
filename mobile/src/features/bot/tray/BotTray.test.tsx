jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("../../../session", () => ({
    useSession: () => ({
        session: {
            user: {
                id: "usr_1",
                email: "owner@example.test",
                display_name: "Owner",
                organizations: [],
            },
        },
    }),
}));
jest.mock("@console/api/assistant", () => ({
    listTray: jest.fn(),
    approveTray: jest.fn(),
    deleteTrayItem: jest.fn(),
    isReauthRequired: jest.fn(),
}));
jest.mock("../reauth/reauth", () => ({
    verifyPassword: jest.fn(),
}));

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import {
    approveTray,
    deleteTrayItem,
    isReauthRequired,
    listTray,
    type AssistantTrayItem,
} from "@console/api/assistant";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { verifyPassword } from "../reauth/reauth";
import { botThreadMessages, resetBotThreadMessages } from "../thread/threadMessages";
import { BotTray } from "./BotTray";
import { publishBotTrayUpdate, resetBotTrayUpdates } from "./trayUpdates";

const mockListTray = listTray as unknown as jest.Mock;
const mockApproveTray = approveTray as unknown as jest.Mock;
const mockDeleteTrayItem = deleteTrayItem as unknown as jest.Mock;
const mockIsReauthRequired = isReauthRequired as unknown as jest.Mock;
const mockVerifyPassword = verifyPassword as unknown as jest.Mock;

function trayItem(overrides: Partial<AssistantTrayItem> = {}): AssistantTrayItem {
    return {
        id: "item_1",
        thread_id: "t1",
        turn_id: "turn_1",
        kind: "server",
        affordance_id: null,
        summary: "Import the knowledge base",
        diff: null,
        risk: "R2",
        destructive: false,
        state: "pending",
        payload: {},
        error: null,
        created_at: 1,
        updated_at: 1,
        applied_at: null,
        version: 1,
        ...overrides,
    };
}

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

function reauthError(): Error {
    return Object.assign(new Error("reauthenticate"), { status: 403, code: "reauth_required" });
}

beforeEach(() => {
    setLocale("en-US");
    resetBotTrayUpdates();
    resetBotThreadMessages();
    mockListTray.mockReset();
    mockListTray.mockResolvedValue({ items: [], next_cursor: null });
    mockApproveTray.mockReset();
    mockDeleteTrayItem.mockReset();
    mockVerifyPassword.mockReset();
    mockIsReauthRequired.mockReset();
    mockIsReauthRequired.mockImplementation(
        (error: unknown) =>
            typeof error === "object" &&
            error !== null &&
            (error as { code?: unknown }).code === "reauth_required",
    );
});

describe("BotTray", () => {
    it("loads the tray, lists server actions and labels UI items as desktop only", async () => {
        let resolveLoad: (value: unknown) => void = () => undefined;
        mockListTray.mockReturnValue(
            new Promise((resolve) => {
                resolveLoad = resolve;
            }),
        );
        const server = trayItem({ id: "srv_1", summary: "Import the knowledge base" });
        const ui = trayItem({
            id: "ui_1",
            kind: "ui",
            affordance_id: "save",
            summary: "Save the greeting",
            diff: '~ f greeting text "Greeting" ="Hi" (2c)',
        });
        await wrap(<BotTray orgId="org_1" threadId="t1" />);
        expect(mockListTray).toHaveBeenCalledWith("org_1", "t1");
        expect(screen.getByTestId("bot-tray-loading")).toBeTruthy();
        await act(async () => {
            resolveLoad({ items: [server, ui], next_cursor: null });
        });
        await waitFor(() => expect(screen.getByTestId("bot-tray")).toBeTruthy());
        expect(screen.getByText("2 changes ready")).toBeTruthy();
        expect(screen.queryByTestId("bot-tray-list")).toBeNull();
        await fireEvent.press(screen.getByTestId("bot-tray-toggle"));
        expect(screen.getByText("Import the knowledge base")).toBeTruthy();
        expect(screen.getByTestId("bot-tray-approve-srv_1")).toBeTruthy();
        expect(screen.getByTestId("bot-tray-dismiss-srv_1")).toBeTruthy();
        expect(screen.getByText("Available on the desktop Console")).toBeTruthy();
        expect(screen.getByTestId("bot-tray-desktop-ui_1")).toBeTruthy();
        expect(screen.queryByTestId("bot-tray-approve-ui_1")).toBeNull();
        expect(screen.queryByTestId("bot-tray-dismiss-ui_1")).toBeNull();
        expect(screen.getByTestId("bot-tray-diff-ui_1").props.children).toBe(
            '~ f greeting text "Greeting" ="Hi" (2c)',
        );
        await fireEvent.press(screen.getByTestId("bot-tray-toggle"));
        expect(screen.queryByTestId("bot-tray-list")).toBeNull();
    });

    it("approves a pending server item and appends the applied line", async () => {
        const pending = trayItem({ id: "srv_1" });
        mockListTray.mockResolvedValue({ items: [pending], next_cursor: null });
        mockApproveTray.mockResolvedValue({
            thread_id: "t1",
            applied: 1,
            stale: 0,
            items: [trayItem({ id: "srv_1", state: "applied", applied_at: 10 })],
        });
        await wrap(<BotTray orgId="org_1" threadId="t1" />);
        await waitFor(() => expect(screen.getByTestId("bot-tray")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-tray-toggle"));
        await fireEvent.press(screen.getByTestId("bot-tray-approve-srv_1"));
        await waitFor(() =>
            expect(mockApproveTray).toHaveBeenCalledWith("org_1", "t1", ["srv_1"]),
        );
        await waitFor(() => expect(screen.getByText("applied")).toBeTruthy());
        expect(screen.queryByTestId("bot-tray-approve-srv_1")).toBeNull();
        expect(botThreadMessages("t1").map((message) => message.text)).toContain(
            translate("assistant.appliedOne"),
        );
    });

    it("dismisses a pending server item", async () => {
        mockListTray.mockResolvedValue({
            items: [trayItem({ id: "srv_2", summary: "Remove me" })],
            next_cursor: null,
        });
        mockDeleteTrayItem.mockResolvedValue(undefined);
        await wrap(<BotTray orgId="org_1" threadId="t1" />);
        await waitFor(() => expect(screen.getByTestId("bot-tray")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-tray-toggle"));
        await fireEvent.press(screen.getByTestId("bot-tray-dismiss-srv_2"));
        await waitFor(() =>
            expect(mockDeleteTrayItem).toHaveBeenCalledWith("org_1", "t1", "srv_2"),
        );
        await waitFor(() =>
            expect(screen.queryByTestId("bot-tray-item-srv_2")).toBeNull(),
        );
    });

    it("refreshes the tray from a tray.update stream event", async () => {
        await wrap(<BotTray orgId="org_1" threadId="t1" />);
        await waitFor(() => expect(mockListTray).toHaveBeenCalledTimes(1));
        await waitFor(() => expect(screen.queryByTestId("bot-tray-loading")).toBeNull());
        expect(screen.queryByTestId("bot-tray")).toBeNull();
        await act(async () => {
            publishBotTrayUpdate("t1", [
                trayItem({ id: "srv_9", summary: "Streamed change" }),
            ]);
        });
        await waitFor(() => expect(screen.getByTestId("bot-tray")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-tray-toggle"));
        expect(screen.getByText("Streamed change")).toBeTruthy();
    });

    it("asks for the password after reauth_required and retries approval once", async () => {
        const item = trayItem({
            id: "srv_3",
            summary: "Disconnect the WhatsApp channel",
            risk: "R3",
            destructive: true,
        });
        mockListTray.mockResolvedValue({ items: [item], next_cursor: null });
        mockApproveTray
            .mockRejectedValueOnce(reauthError())
            .mockResolvedValueOnce({
                thread_id: "t1",
                applied: 1,
                stale: 0,
                items: [trayItem({ id: "srv_3", state: "applied", applied_at: 20 })],
            });
        mockVerifyPassword.mockResolvedValue(1700000000);
        await wrap(<BotTray orgId="org_1" threadId="t1" />);
        await waitFor(() => expect(screen.getByTestId("bot-tray")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-tray-toggle"));
        expect(screen.getByText("destructive")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("bot-tray-approve-srv_3"));
        await waitFor(() => expect(screen.getByTestId("bot-reauth-sheet")).toBeTruthy());
        expect(screen.getByText(translate("assistant.reauthTitle"))).toBeTruthy();
        expect(screen.getByTestId("bot-reauth-email-input").props.value).toBe(
            "owner@example.test",
        );
        expect(mockApproveTray).toHaveBeenCalledTimes(1);
        await fireEvent.changeText(
            screen.getByTestId("bot-reauth-password-input"),
            "correct horse",
        );
        await fireEvent.press(screen.getByTestId("bot-reauth-confirm"));
        await waitFor(() =>
            expect(mockVerifyPassword).toHaveBeenCalledWith(
                "owner@example.test",
                "correct horse",
            ),
        );
        await waitFor(() => expect(mockApproveTray).toHaveBeenCalledTimes(2));
        expect(mockApproveTray.mock.calls[1]).toEqual([
            "org_1",
            "t1",
            ["srv_3"],
            1700000000,
        ]);
        await waitFor(() => expect(screen.queryByTestId("bot-reauth-sheet")).toBeNull());
        expect(screen.getByText("applied")).toBeTruthy();
        expect(botThreadMessages("t1").map((message) => message.text)).toContain(
            translate("assistant.appliedOne"),
        );
    });

    it("keeps the sheet open with the failure message when reauthentication fails", async () => {
        const item = trayItem({
            id: "srv_4",
            risk: "R3",
            destructive: true,
        });
        mockListTray.mockResolvedValue({ items: [item], next_cursor: null });
        mockApproveTray.mockRejectedValueOnce(reauthError());
        mockVerifyPassword.mockRejectedValue(new Error("invalid credentials"));
        await wrap(<BotTray orgId="org_1" threadId="t1" />);
        await waitFor(() => expect(screen.getByTestId("bot-tray")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-tray-toggle"));
        await fireEvent.press(screen.getByTestId("bot-tray-approve-srv_4"));
        await waitFor(() => expect(screen.getByTestId("bot-reauth-sheet")).toBeTruthy());
        await fireEvent.changeText(
            screen.getByTestId("bot-reauth-password-input"),
            "wrong password",
        );
        await fireEvent.press(screen.getByTestId("bot-reauth-confirm"));
        await waitFor(() =>
            expect(screen.getByTestId("bot-reauth-error").props.children).toBe(
                translate("assistant.reauthFailed"),
            ),
        );
        expect(screen.getByTestId("bot-reauth-sheet")).toBeTruthy();
        expect(mockApproveTray).toHaveBeenCalledTimes(1);
    });

    it("shows an error with retry when the tray cannot be loaded", async () => {
        mockListTray
            .mockRejectedValueOnce(new Error("offline"))
            .mockResolvedValueOnce({
                items: [trayItem({ id: "srv_5", summary: "Recovered change" })],
                next_cursor: null,
            });
        await wrap(<BotTray orgId="org_1" threadId="t1" />);
        await waitFor(() => expect(screen.getByTestId("bot-tray-error")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-tray-retry"));
        await waitFor(() => expect(screen.getByTestId("bot-tray")).toBeTruthy());
        expect(screen.getByText("1 change ready")).toBeTruthy();
    });
});
