import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { forceLocale, translate } from "../../i18n";
import {
    NotificationGuidance,
    isNotificationsActive,
    notificationGuidanceKeys,
    notificationShortStateKey,
    notificationStatusView,
} from "./NotificationGuidance";

beforeEach(() => {
    forceLocale("en-US");
});

describe("notification state helpers", () => {
    it("derives whether a device is active for each capability", () => {
        expect(isNotificationsActive("push", "granted", "on")).toBe(true);
        expect(isNotificationsActive("push", "granted", "unset")).toBe(false);
        expect(isNotificationsActive("push", "default", "on")).toBe(false);
        expect(isNotificationsActive("page-only", "granted", "on")).toBe(true);
        expect(isNotificationsActive("desktop-app", "default", "on")).toBe(true);
        expect(isNotificationsActive("desktop-app", "denied", "on")).toBe(true);
        expect(isNotificationsActive("insecure", "granted", "on")).toBe(false);
        expect(isNotificationsActive("unsupported", "granted", "on")).toBe(false);
    });

    it("maps every capability and permission to a status line", () => {
        expect(notificationStatusView("insecure", "granted", "on")).toMatchObject({
            labelKey: "notifications.statusInsecure",
            tone: "attention",
            active: false,
        });
        expect(notificationStatusView("unsupported", "default", "unset")).toMatchObject({
            labelKey: "notifications.statusUnsupported",
            tone: "muted",
            active: false,
        });
        expect(notificationStatusView("push", "denied", "on")).toMatchObject({
            labelKey: "notifications.statusBlocked",
            tone: "danger",
            active: false,
        });
        expect(notificationStatusView("desktop-app", "denied", "on")).toMatchObject({
            labelKey: "notifications.statusActiveApp",
            tone: "success",
            active: true,
        });
        expect(notificationStatusView("page-only", "granted", "on")).toMatchObject({
            labelKey: "notifications.statusActivePage",
            tone: "success",
            active: true,
        });
        expect(notificationStatusView("push", "granted", "on")).toMatchObject({
            labelKey: "notifications.statusActive",
            tone: "success",
            active: true,
        });
        expect(notificationStatusView("push", "default", "unset")).toMatchObject({
            labelKey: "notifications.statusOff",
            tone: "attention",
            active: false,
        });
    });

    it("maps the short account menu state", () => {
        expect(notificationShortStateKey("insecure", "default", "unset")).toBe(
            "shell.notificationsInsecure",
        );
        expect(notificationShortStateKey("unsupported", "default", "unset")).toBe(
            "shell.notificationsUnsupported",
        );
        expect(notificationShortStateKey("push", "denied", "on")).toBe(
            "shell.notificationsBlocked",
        );
        expect(notificationShortStateKey("push", "granted", "on")).toBe(
            "shell.notificationsEnabled",
        );
        expect(notificationShortStateKey("push", "default", "unset")).toBe(
            "shell.notificationsOff",
        );
        expect(notificationShortStateKey("desktop-app", "default", "on")).toBe(
            "shell.notificationsEnabled",
        );
    });
});

describe("notificationGuidanceKeys", () => {
    it("explains how to allow notifications for each browser family", () => {
        expect(notificationGuidanceKeys("push", "chromium", "denied", true)).toEqual([
            "notifications.guidanceDeniedChrome",
        ]);
        expect(notificationGuidanceKeys("push", "unknown", "denied", true)).toEqual([
            "notifications.guidanceDeniedChrome",
        ]);
        expect(notificationGuidanceKeys("push", "firefox", "denied", true)).toEqual([
            "notifications.guidanceDeniedFirefox",
        ]);
        expect(notificationGuidanceKeys("push", "brave", "denied", true)).toEqual([
            "notifications.guidanceDeniedBrave",
        ]);
        expect(notificationGuidanceKeys("push", "safari", "denied", true)).toEqual([
            "notifications.guidanceDeniedSafari",
        ]);
        expect(notificationGuidanceKeys("page-only", "ios-browser", "denied", true)).toEqual([
            "notifications.guidanceDeniedSafari",
            "notifications.guidanceIos",
        ]);
    });

    it("explains Brave push settings, page-only mode and server delivery", () => {
        expect(notificationGuidanceKeys("page-only", "brave", "granted", true)).toEqual([
            "notifications.guidanceBravePush",
            "notifications.guidancePageOnly",
        ]);
        expect(notificationGuidanceKeys("page-only", "brave", "granted", false)).toEqual([
            "notifications.guidancePageOnly",
            "notifications.guidanceServerOff",
        ]);
        expect(notificationGuidanceKeys("page-only", "firefox", "granted", true)).toEqual([
            "notifications.guidancePageOnly",
        ]);
        expect(notificationGuidanceKeys("page-only", "chromium", "granted", false)).toEqual([
            "notifications.guidancePageOnly",
            "notifications.guidanceServerOff",
        ]);
        expect(notificationGuidanceKeys("page-only", "ios-browser", "granted", true)).toEqual([
            "notifications.guidanceIos",
            "notifications.guidancePageOnly",
        ]);
    });

    it("explains insecure, unsupported, desktop-app and active server states", () => {
        expect(notificationGuidanceKeys("insecure", "chromium", "default", true)).toEqual([
            "notifications.guidanceInsecure",
        ]);
        expect(notificationGuidanceKeys("unsupported", "unknown", "default", true)).toEqual([
            "notifications.guidanceUnsupported",
        ]);
        expect(notificationGuidanceKeys("desktop-app", "unknown", "denied", true)).toEqual([
            "notifications.guidanceDesktopApp",
        ]);
        expect(notificationGuidanceKeys("push", "chromium", "granted", false)).toEqual([
            "notifications.guidanceServerOff",
        ]);
        expect(notificationGuidanceKeys("push", "chromium", "granted", true)).toEqual([]);
    });
});

describe("NotificationGuidance", () => {
    it("renders each guidance sentence with a heading", () => {
        render(
            <NotificationGuidance
                state="page-only"
                hint="brave"
                permission="granted"
                serverEnabled
            />,
        );

        expect(
            screen.getByRole("note", { name: translate("notifications.guidanceTitle") }),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.guidanceBravePush")),
        ).toBeInTheDocument();
        expect(
            screen.getByText(translate("notifications.guidancePageOnly")),
        ).toBeInTheDocument();
    });

    it("renders nothing when there is no guidance", () => {
        const { container } = render(
            <NotificationGuidance
                state="push"
                hint="chromium"
                permission="granted"
                serverEnabled
            />,
        );

        expect(container).toBeEmptyDOMElement();
    });

    it("renders in Portuguese", () => {
        forceLocale("pt-BR");
        render(
            <NotificationGuidance
                state="insecure"
                hint="chromium"
                permission="default"
                serverEnabled={null}
            />,
        );

        expect(screen.getByText(translate("notifications.guidanceInsecure"))).toBeInTheDocument();
    });
});
