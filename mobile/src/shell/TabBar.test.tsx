jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen } from "@testing-library/react-native";
import { Dimensions, StyleSheet } from "react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import { I18nProvider, setLocale } from "../i18n";
import { flatCatalogs } from "../i18n/catalog";
import { ThemeProvider } from "../theme";
import { ShellTabBar, shouldKeepAccountTab } from "./TabBar";

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

const ORIGINAL_WINDOW = Dimensions.get("window");

async function setWindowDimensions(width: number, fontScale: number) {
    await act(async () => {
        const metrics = { ...ORIGINAL_WINDOW, width, height: 844, fontScale };
        Dimensions.set({ window: metrics, screen: metrics });
    });
}

afterEach(async () => {
    setLocale("en-US");
    await act(async () => {
        Dimensions.set({ window: ORIGINAL_WINDOW, screen: ORIGINAL_WINDOW });
    });
});

describe("ShellTabBar", () => {
    it("shows the four Console labels with unread badges", async () => {
        setLocale("en-US");
        await wrap(
            <ShellTabBar active="inbox" inboxUnread={3} internalUnread={2} onSelect={jest.fn()} />,
        );
        expect(screen.getByTestId("tab-inbox").props.accessibilityLabel).toBe("Customer service");
        expect(screen.getByTestId("tab-internal").props.accessibilityLabel).toBe("Internal");
        expect(screen.getByTestId("tab-bot").props.accessibilityLabel).toBe(
            flatCatalogs["en-US"]["assistant.headerTitle"],
        );
        expect(screen.getByTestId("tab-account").props.accessibilityLabel).toBe("Account");
        expect(screen.getByTestId("tab-inbox").props.accessibilityState).toEqual({
            selected: true,
        });
        expect(screen.getByText("Customer service")).toBeTruthy();
        expect(screen.getByText("3")).toBeTruthy();
        expect(screen.getByText("2")).toBeTruthy();
        expect(screen.getByTestId("tab-inbox-badge").props.accessibilityLabel).toBe("3 unread");
        expect(screen.queryByTestId("tab-bot-badge")).toBeNull();
        expect(screen.queryByTestId("tab-account-badge")).toBeNull();
    });

    it("hides badges at zero and marks the selected tab", async () => {
        setLocale("en-US");
        await wrap(
            <ShellTabBar
                active="account"
                inboxUnread={0}
                internalUnread={0}
                onSelect={jest.fn()}
            />,
        );
        expect(screen.queryByTestId("tab-inbox-badge")).toBeNull();
        expect(screen.queryByTestId("tab-internal-badge")).toBeNull();
        expect(screen.getByTestId("tab-account").props.accessibilityState).toEqual({
            selected: true,
        });
    });

    it("calls onSelect with the pressed tab", async () => {
        setLocale("en-US");
        const onSelect = jest.fn();
        await wrap(
            <ShellTabBar active="inbox" inboxUnread={1} internalUnread={0} onSelect={onSelect} />,
        );
        await fireEvent.press(screen.getByTestId("tab-bot"));
        await fireEvent.press(screen.getByTestId("tab-account"));
        expect(onSelect).toHaveBeenNthCalledWith(1, "bot");
        expect(onSelect).toHaveBeenNthCalledWith(2, "account");
    });

    it("uses the Portuguese Console labels after the locale switch", async () => {
        setLocale("pt-BR");
        await wrap(
            <ShellTabBar active="inbox" inboxUnread={1} internalUnread={0} onSelect={jest.fn()} />,
        );
        const pt = flatCatalogs["pt-BR"];
        expect(screen.getByTestId("tab-inbox").props.accessibilityLabel).toBe(
            pt["shell.navInbox"],
        );
        expect(screen.getByTestId("tab-internal").props.accessibilityLabel).toBe(
            pt["inbox.scopeInternal"],
        );
        expect(screen.getByTestId("tab-account").props.accessibilityLabel).toBe(
            pt["shell.accountName"],
        );
        expect(screen.getByTestId("tab-inbox-badge").props.accessibilityLabel).toBe(
            pt["navigation.unreadCount"].replace("{count}", "1"),
        );
    });

    it.each([
        ["gestures", { top: 44, right: 0, bottom: 24, left: 0 }],
        ["three-button navigation", { top: 24, right: 0, bottom: 48, left: 0 }],
        ["side cutout", { top: 24, right: 0, bottom: 16, left: 36 }],
        ["zero", { top: 0, right: 0, bottom: 0, left: 0 }],
    ])("adds the device inset to the tab bar spacing for %s", async (_name, insets) => {
        setLocale("en-US");
        await wrap(
            <SafeAreaInsetsContext.Provider value={insets}>
                <ShellTabBar active="inbox" onSelect={jest.fn()} />
            </SafeAreaInsetsContext.Provider>,
        );
        const bar = StyleSheet.flatten(screen.getByTestId("shell-tabbar").props.style);
        expect(bar.paddingBottom).toBe(insets.bottom);
        expect(bar.paddingLeft).toBe(insets.left);
        expect(bar.paddingRight).toBe(insets.right);
        expect(bar.backgroundColor).not.toBeUndefined();
        const tab = StyleSheet.flatten(screen.getByTestId("tab-inbox").props.style);
        expect(tab.minHeight).toBe(56);
        expect(tab.paddingVertical).toBe(6);
    });

    it("does not show Contacts on a server without the capability", async () => {
        await setWindowDimensions(412, 1);
        setLocale("en-US");
        await wrap(<ShellTabBar active="inbox" onSelect={jest.fn()} />);
        expect(screen.queryByTestId("tab-contacts")).toBeNull();
        expect(screen.getAllByRole("tab").map((tab) => tab.props.testID)).toEqual([
            "tab-inbox",
            "tab-internal",
            "tab-bot",
            "tab-account",
        ]);
    });

    it("places Contacts between Internal and the assistant tab when the capability exists", async () => {
        await setWindowDimensions(412, 1);
        setLocale("pt-BR");
        const onSelect = jest.fn();
        await wrap(
            <ShellTabBar active="contacts" contactsAvailable onSelect={onSelect} />,
        );
        expect(screen.getAllByRole("tab").map((tab) => tab.props.testID)).toEqual([
            "tab-inbox",
            "tab-internal",
            "tab-contacts",
            "tab-bot",
            "tab-account",
        ]);
        expect(screen.getByTestId("tab-contacts").props.accessibilityLabel).toBe(
            flatCatalogs["pt-BR"]["contacts.title"],
        );
        expect(screen.getByTestId("tab-contacts").props.accessibilityState).toEqual({
            selected: true,
        });
        await fireEvent.press(screen.getByTestId("tab-contacts"));
        expect(onSelect).toHaveBeenCalledWith("contacts");
    });

    it.each([
        [320, 1],
        [360, 1],
        [412, 1.3],
    ])("drops Account from the bar at %i dp with font scale %s", async (width, fontScale) => {
        await setWindowDimensions(width, fontScale);
        setLocale("pt-BR");
        await wrap(<ShellTabBar active="inbox" contactsAvailable onSelect={jest.fn()} />);
        expect(screen.getAllByRole("tab").map((tab) => tab.props.testID)).toEqual([
            "tab-inbox",
            "tab-internal",
            "tab-contacts",
            "tab-bot",
        ]);
        expect(screen.queryByTestId("tab-account")).toBeNull();
        expect(screen.getByText(flatCatalogs["pt-BR"]["shell.navInbox"])).toBeTruthy();
    });

    it("keeps all five tabs at 412 dp with the normal font", async () => {
        await setWindowDimensions(412, 1);
        setLocale("pt-BR");
        await wrap(<ShellTabBar active="inbox" contactsAvailable onSelect={jest.fn()} />);
        expect(screen.getAllByRole("tab")).toHaveLength(5);
        expect(screen.getByTestId("tab-account")).toBeTruthy();
    });

    it("evaluates the five-tab fit from the available width and font scale", () => {
        const pt = flatCatalogs["pt-BR"];
        const labels = [
            pt["shell.navInbox"],
            pt["inbox.scopeInternal"],
            pt["contacts.title"],
            pt["assistant.headerTitle"],
            pt["shell.accountName"],
        ];
        expect(shouldKeepAccountTab(false, 320, 1, labels)).toBe(true);
        expect(shouldKeepAccountTab(true, 360, 1, labels)).toBe(false);
        expect(shouldKeepAccountTab(true, 320, 1, labels)).toBe(false);
        expect(shouldKeepAccountTab(true, 412, 1, labels)).toBe(true);
        expect(shouldKeepAccountTab(true, 412, 1.3, labels)).toBe(false);
        expect(shouldKeepAccountTab(true, 0, 1, labels)).toBe(true);
    });
});
