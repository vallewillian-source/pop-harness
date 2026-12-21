jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

const mockPush = jest.fn();
const mockReplace = jest.fn();
let mockPathname = "/orgs/org_1/bot";
jest.mock("expo-router", () => ({
    useRouter: () => ({ push: mockPush, replace: mockReplace }),
    usePathname: () => mockPathname,
}));

jest.mock("@console/api/assistant", () => ({
    listThreads: jest.fn(),
    createThread: jest.fn(),
}));

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { createThread, listThreads } from "@console/api/assistant";
import { ApiError } from "@console/api/client";
import { lastThreadByOrg, resetAssistantThreadMemory } from "@console/components/assistant/threadMemory";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { BotHistoryScreen } from "./BotHistoryScreen";

const mockListThreads = listThreads as unknown as jest.Mock;
const mockCreateThread = createThread as unknown as jest.Mock;

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

function thread(id: string, title: string, updatedAt = 1_700_000_100_000) {
    return {
        id,
        title,
        status: "open",
        conversation_id: `conv-${id}`,
        created_at: 1_700_000_000_000,
        updated_at: updatedAt,
        version: 1,
    };
}

beforeEach(() => {
    setLocale("en-US");
    resetAssistantThreadMemory();
    mockPush.mockReset();
    mockReplace.mockReset();
    mockListThreads.mockReset();
    mockCreateThread.mockReset();
    mockPathname = "/orgs/org_1/bot";
});

describe("BotHistoryScreen", () => {
    it("shows the loading skeleton while the list request is pending", async () => {
        mockListThreads.mockReturnValue(new Promise(() => undefined));
        await wrap(<BotHistoryScreen orgId="org_1" />);
        expect(screen.getByTestId("bot-history-loading")).toBeTruthy();
    });

    it("lists threads and opens the selected conversation", async () => {
        mockListThreads.mockResolvedValue({
            items: [thread("t1", "First question"), thread("t2", "")],
            next_cursor: null,
        });
        await wrap(<BotHistoryScreen orgId="org_1" />);
        expect(screen.getByTestId("bot-history-screen")).toBeTruthy();
        await waitFor(() => expect(screen.getByText("First question")).toBeTruthy());
        expect(screen.getByTestId("bot-new-conversation")).toBeTruthy();
        expect(screen.getByText(translate("assistant.historyTitle"))).toBeTruthy();
        expect(mockListThreads).toHaveBeenCalledWith("org_1");
        const first = screen.getByTestId("bot-thread-t1");
        await fireEvent.press(first);
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/bot/t1");
        expect(lastThreadByOrg.get("org_1")).toBe("t1");
        await fireEvent.press(screen.getByTestId("bot-thread-t2"));
        expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/bot/t2");
    });

    it("shows the empty state and creates a new thread once while the request runs", async () => {
        mockListThreads.mockResolvedValue({ items: [], next_cursor: null });
        let resolveCreate: (value: unknown) => void = () => undefined;
        mockCreateThread.mockReturnValue(
            new Promise((resolve) => {
                resolveCreate = resolve;
            }),
        );
        await wrap(<BotHistoryScreen orgId="org_1" />);
        await waitFor(() => expect(screen.getByTestId("bot-history-empty")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-new-conversation"));
        expect(mockCreateThread).toHaveBeenCalledTimes(1);
        expect(mockCreateThread).toHaveBeenCalledWith("org_1");
        expect(screen.getByTestId("bot-new-conversation").props.accessibilityState).toMatchObject({
            disabled: true,
            busy: true,
        });
        await fireEvent.press(screen.getByTestId("bot-new-conversation"));
        expect(mockCreateThread).toHaveBeenCalledTimes(1);
        resolveCreate(thread("t3", "New conversation"));
        await waitFor(() =>
            expect(mockPush).toHaveBeenCalledWith("/orgs/org_1/bot/t3"),
        );
        expect(lastThreadByOrg.get("org_1")).toBe("t3");
    });

    it("shows an error with retry and reloads the list", async () => {
        mockListThreads.mockRejectedValueOnce(new Error("offline")).mockResolvedValueOnce({
            items: [thread("t1", "Recovered thread")],
            next_cursor: null,
        });
        await wrap(<BotHistoryScreen orgId="org_1" />);
        await waitFor(() => expect(screen.getByTestId("bot-history-error")).toBeTruthy());
        expect(screen.getByText(translate("assistant.error"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("bot-history-retry"));
        await waitFor(() => expect(screen.getByText("Recovered thread")).toBeTruthy());
        expect(mockListThreads).toHaveBeenCalledTimes(2);
    });

    it("shows the disabled state when the assistant is off", async () => {
        mockListThreads.mockRejectedValue(new ApiError(404, "not_found", "disabled"));
        await wrap(<BotHistoryScreen orgId="org_1" />);
        await waitFor(() => expect(screen.getByTestId("bot-history-disabled")).toBeTruthy());
        expect(screen.getByText(translate("assistant.disabledTitle"))).toBeTruthy();
        expect(screen.queryByTestId("bot-new-conversation")).toBeNull();
    });

    it("keeps the list and shows an alert when creating a thread fails", async () => {
        mockListThreads.mockResolvedValue({
            items: [thread("t1", "Existing thread")],
            next_cursor: null,
        });
        mockCreateThread.mockRejectedValue(new Error("offline"));
        await wrap(<BotHistoryScreen orgId="org_1" />);
        await waitFor(() => expect(screen.getByText("Existing thread")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("bot-new-conversation"));
        await waitFor(() =>
            expect(screen.getByTestId("bot-history-new-error")).toBeTruthy(),
        );
        expect(screen.getByText(translate("assistant.error"))).toBeTruthy();
        expect(mockPush).not.toHaveBeenCalled();
    });
});
