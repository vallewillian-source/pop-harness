jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);

import "../ui/testMocks";
import type { ReactElement } from "react";
import { fireEvent, render, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { SafeAreaInsetsContext } from "react-native-safe-area-context";
import { I18nProvider, setLocale } from "../i18n";
import { flatCatalogs } from "../i18n/catalog";
import { ThemeProvider } from "../theme";
import { ShellTabBar } from "./TabBar";

function wrap(ui: ReactElement) {
    return render(
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>,
    );
}

afterEach(() => {
    setLocale("en-US");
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
});
