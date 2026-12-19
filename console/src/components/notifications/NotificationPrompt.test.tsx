import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { MemoryRouter } from "react-router-dom";
import { forceLocale, translate } from "../../i18n";
import {
    readNotificationPreference,
    readPromptSnoozeUntil,
    snoozeNotificationPrompt,
    writeNotificationPreference,
    writePromptSnoozeUntil,
} from "../../notifications/preferences";
import { NOTIFICATION_PREFERENCE_EVENT } from "./NotificationGuidance";
import { NotificationPrompt } from "./NotificationPrompt";

const ORG = "org_1";
const PREFERENCES_PATH = `poph-console.notifications.${ORG}`;

const sessionState = vi.hoisted(() => ({
    session: { token: "poph_test", scope: "org", orgs: [], kind: "token" } as unknown,
    booting: false,
}));

vi.mock("../../session/Session", () => ({
    useSession: () => ({ session: sessionState.session, booting: sessionState.booting }),
}));

function stubNotification(
    permission: NotificationPermission,
    next: NotificationPermission = permission,
) {
    const notification: {
        permission: NotificationPermission;
        requestPermission: ReturnType<typeof vi.fn>;
    } = {
        permission,
        requestPermission: vi.fn(async () => {
            notification.permission = next;
            return next;
        }),
    };
    vi.stubGlobal("Notification", notification);
    return notification;
}

function renderPrompt(
    path = `/orgs/${ORG}/inbox`,
    variant: "card" | "strip" = "card",
) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <NotificationPrompt orgId={ORG} variant={variant} />
        </MemoryRouter>,
    );
}

beforeEach(() => {
    window.localStorage.clear();
    sessionState.session = { token: "poph_test", scope: "org", orgs: [], kind: "token" };
    sessionState.booting = false;
    vi.stubGlobal("isSecureContext", true);
    vi.stubGlobal("PushManager", undefined);
    delete (window.navigator as { serviceWorker?: unknown }).serviceWorker;
    delete (window.navigator as { brave?: unknown }).brave;
});

afterEach(() => {
    vi.unstubAllGlobals();
    window.localStorage.clear();
    forceLocale("en-US");
    delete (window.navigator as { serviceWorker?: unknown }).serviceWorker;
    delete (window.navigator as { brave?: unknown }).brave;
});

describe("NotificationPrompt visibility", () => {
    it("offers the compact card on the Inbox for the default permission", () => {
        stubNotification("default");
        renderPrompt();

        expect(
            screen.getByRole("dialog", { name: translate("notifications.promptTitle") }),
        ).toBeInTheDocument();
        expect(screen.getByText(translate("notifications.promptBody"))).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("notifications.promptEnable") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("notifications.promptDismiss") }),
        ).toBeInTheDocument();
    });

    it("offers the prompt when permission is granted and the device preference is unset", () => {
        stubNotification("granted");
        renderPrompt();

        expect(
            screen.getByRole("dialog", { name: translate("notifications.promptTitle") }),
        ).toBeInTheDocument();
    });

    it("hides the prompt outside the Inbox", () => {
        stubNotification("default");
        const { container } = renderPrompt(`/orgs/${ORG}/inicio`);

        expect(container).toBeEmptyDOMElement();
    });

    it("hides the prompt until the session is ready", () => {
        stubNotification("default");
        sessionState.booting = true;
        const first = renderPrompt();
        expect(first.container).toBeEmptyDOMElement();
        first.unmount();

        sessionState.booting = false;
        sessionState.session = null;
        const second = renderPrompt();
        expect(second.container).toBeEmptyDOMElement();
    });

    it("hides the prompt once the device preference is set or snoozed", () => {
        stubNotification("granted");
        writeNotificationPreference(ORG, "on");
        const active = renderPrompt();
        expect(active.container).toBeEmptyDOMElement();
        active.unmount();

        writeNotificationPreference(ORG, "off");
        const off = renderPrompt();
        expect(off.container).toBeEmptyDOMElement();
        off.unmount();

        window.localStorage.clear();
        snoozeNotificationPrompt(ORG);
        const snoozed = renderPrompt();
        expect(snoozed.container).toBeEmptyDOMElement();
        snoozed.unmount();

        window.localStorage.clear();
        writePromptSnoozeUntil(ORG, new Date(Date.now() - 1000));
        renderPrompt();
        expect(
            screen.getByRole("dialog", { name: translate("notifications.promptTitle") }),
        ).toBeInTheDocument();
    });

    it("hides the prompt when permission is denied or notifications are unsupported", () => {
        stubNotification("denied");
        const denied = renderPrompt();
        expect(denied.container).toBeEmptyDOMElement();
        denied.unmount();

        vi.stubGlobal("Notification", undefined);
        const unsupported = renderPrompt();
        expect(unsupported.container).toBeEmptyDOMElement();
    });

    it("hides the prompt on an insecure address", () => {
        stubNotification("default");
        vi.stubGlobal("isSecureContext", false);
        const { container } = renderPrompt();

        expect(container).toBeEmptyDOMElement();
    });

    it("renders a single-row strip with the same actions", () => {
        stubNotification("default");
        renderPrompt(`/orgs/${ORG}/inbox`, "strip");

        expect(
            screen.getByRole("region", { name: translate("notifications.promptTitle") }),
        ).toBeInTheDocument();
        expect(screen.queryByText(translate("notifications.promptBody"))).toBeNull();
        expect(
            screen.getByRole("button", { name: translate("notifications.promptEnable") }),
        ).toBeInTheDocument();
        expect(
            screen.getByRole("button", { name: translate("notifications.promptDismiss") }),
        ).toBeInTheDocument();
    });

    it("hides the desktop card at the mobile breakpoint", () => {
        stubNotification("default");
        vi.stubGlobal(
            "matchMedia",
            vi.fn((query: string) => ({
                matches: query.includes("max-width"),
                media: query,
                addEventListener: vi.fn(),
                removeEventListener: vi.fn(),
            })),
        );
        const { container } = renderPrompt();

        expect(container).toBeEmptyDOMElement();
    });

    it("hides the prompt when the preference changes elsewhere", () => {
        stubNotification("default");
        renderPrompt();

        act(() => {
            writeNotificationPreference(ORG, "on");
            window.dispatchEvent(new Event(NOTIFICATION_PREFERENCE_EVENT));
        });

        expect(screen.queryByRole("dialog")).toBeNull();
    });
});

describe("NotificationPrompt actions", () => {
    it("calls enable synchronously in the click handler and hides on success", async () => {
        const notification = stubNotification("default", "granted");
        renderPrompt();

        fireEvent.click(
            screen.getByRole("button", { name: translate("notifications.promptEnable") }),
        );

        expect(notification.requestPermission).toHaveBeenCalledTimes(1);

        await waitFor(() => {
            expect(screen.queryByRole("dialog")).toBeNull();
        });
        expect(readNotificationPreference(ORG)).toBe("on");
        expect(readPromptSnoozeUntil(ORG)).toBeNull();
    });

    it("snoozes for 14 days from Not now", () => {
        stubNotification("default");
        const now = Date.now();
        renderPrompt();

        fireEvent.click(
            screen.getByRole("button", { name: translate("notifications.promptDismiss") }),
        );

        expect(screen.queryByRole("dialog")).toBeNull();
        const until = readPromptSnoozeUntil(ORG);
        expect(until).not.toBeNull();
        const remaining = (until ?? 0) - now;
        expect(remaining).toBeGreaterThanOrEqual(14 * 24 * 60 * 60 * 1000 - 5000);
        expect(remaining).toBeLessThanOrEqual(14 * 24 * 60 * 60 * 1000 + 5000);
        expect(window.localStorage.getItem(PREFERENCES_PATH)).toBeNull();
        expect(readNotificationPreference(ORG)).toBe("unset");
    });

    it("closes on Escape and returns focus to the element that opened it", async () => {
        stubNotification("default");
        render(
            <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
                <button type="button">Outside</button>
                <NotificationPrompt orgId={ORG} variant="card" />
            </MemoryRouter>,
        );
        const outside = screen.getByRole("button", { name: "Outside" });
        const enable = screen.getByRole("button", { name: translate("notifications.promptEnable") });
        outside.focus();
        enable.focus();
        expect(enable).toHaveFocus();

        fireEvent.keyDown(document, { key: "Escape" });

        await waitFor(() => {
            expect(screen.queryByRole("dialog")).toBeNull();
        });
        expect(outside).toHaveFocus();
        expect(readPromptSnoozeUntil(ORG)).not.toBeNull();
    });

    it("does not close on Escape while another menu is open", () => {
        stubNotification("default");
        render(
            <MemoryRouter initialEntries={[`/orgs/${ORG}/inbox`]}>
                <div role="menu" aria-label="Open menu" />
                <NotificationPrompt orgId={ORG} variant="card" />
            </MemoryRouter>,
        );

        fireEvent.keyDown(document, { key: "Escape" });

        expect(screen.getByRole("dialog")).toBeInTheDocument();
    });
});
