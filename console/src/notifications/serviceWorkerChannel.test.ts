import { describe, expect, it, vi } from "vitest";
import { pwa as enUSPwa } from "../i18n/en-US/pwa";
import {
    NOTIFICATION_TEMPLATE_KEYS,
    onNotificationClick,
    onSubscriptionChanged,
    postNotificationTemplates,
    type NotificationTemplateStrings,
    type ServiceWorkerMessageSource,
} from "./serviceWorkerChannel";

const STRINGS: NotificationTemplateStrings = {
    pushTitleMessage: enUSPwa.pushTitleMessage,
    pushBodyMessage: enUSPwa.pushBodyMessage,
    pushTitleAssigned: enUSPwa.pushTitleAssigned,
    pushBodyAssigned: enUSPwa.pushBodyAssigned,
};

type MessageListener = (event: MessageEvent) => void;

function fakeSource() {
    const listeners = new Set<MessageListener>();
    const addEventListener = vi.fn((type: string, listener: MessageListener) => {
        if (type === "message") listeners.add(listener);
    });
    const removeEventListener = vi.fn((type: string, listener: MessageListener) => {
        if (type === "message") listeners.delete(listener);
    });
    const dispatch = (data: unknown) => {
        for (const listener of listeners) {
            listener({ data } as MessageEvent);
        }
    };
    return {
        source: { addEventListener, removeEventListener } as unknown as ServiceWorkerMessageSource,
        addEventListener,
        removeEventListener,
        dispatch,
        listeners,
    };
}

function fakeContainer(active: { postMessage: ReturnType<typeof vi.fn> } | null) {
    return {
        ready: Promise.resolve({ active }),
    } as unknown as ServiceWorkerContainer;
}

describe("postNotificationTemplates", () => {
    it("posts version 1 templates to the active service worker", async () => {
        const postMessage = vi.fn();
        const posted = await postNotificationTemplates(
            { locale: "en-US", strings: STRINGS },
            fakeContainer({ postMessage }),
        );
        expect(posted).toBe(true);
        expect(postMessage).toHaveBeenCalledWith({
            type: "notification-templates",
            version: 1,
            locale: "en-US",
            strings: STRINGS,
        });
        expect(Object.keys(STRINGS).sort()).toEqual([...NOTIFICATION_TEMPLATE_KEYS].sort());
    });

    it("returns false when the container is missing", async () => {
        const posted = await postNotificationTemplates(
            { locale: "en-US", strings: STRINGS },
            null,
        );
        expect(posted).toBe(false);
    });

    it("returns false when there is no active worker", async () => {
        const posted = await postNotificationTemplates(
            { locale: "en-US", strings: STRINGS },
            fakeContainer(null),
        );
        expect(posted).toBe(false);
    });

    it("returns false when ready rejects", async () => {
        const container = {
            ready: Promise.reject(new Error("no registration")),
        } as unknown as ServiceWorkerContainer;
        const posted = await postNotificationTemplates(
            { locale: "en-US", strings: STRINGS },
            container,
        );
        expect(posted).toBe(false);
    });
});

describe("onNotificationClick", () => {
    it("delivers same-origin click urls and ignores unrelated messages", () => {
        const harness = fakeSource();
        const handler = vi.fn();
        const stop = onNotificationClick(handler, harness.source);
        const origin = globalThis.location.origin;

        harness.dispatch({ type: "notification-click", url: "/orgs/org-1/inbox/conv-1" });
        expect(handler).toHaveBeenCalledWith(`${origin}/orgs/org-1/inbox/conv-1`);

        harness.dispatch({
            type: "notification-click",
            url: `${origin}/orgs/org-1/inbox/conv-2?tab=chat`,
        });
        expect(handler).toHaveBeenLastCalledWith(
            `${origin}/orgs/org-1/inbox/conv-2?tab=chat`,
        );

        harness.dispatch({ type: "notification-click", url: "https://evil.example/steal" });
        harness.dispatch({ type: "notification-click", url: "//evil.example/steal" });
        harness.dispatch({ type: "notification-click", url: "" });
        harness.dispatch({ type: "notification-click", url: 42 });
        harness.dispatch({ type: "subscription-changed" });
        harness.dispatch(null);
        expect(handler).toHaveBeenCalledTimes(2);

        stop();
        expect(harness.removeEventListener).toHaveBeenCalledOnce();
        harness.dispatch({ type: "notification-click", url: "/orgs/org-1/inbox/conv-3" });
        expect(handler).toHaveBeenCalledTimes(2);
    });

    it("accepts only root-relative paths and explicit same-origin http urls", () => {
        const harness = fakeSource();
        const handler = vi.fn();
        onNotificationClick(handler, harness.source);
        const origin = globalThis.location.origin;

        const accepted: Array<{ url: string; expected: string }> = [
            { url: "/inbox/42", expected: `${origin}/inbox/42` },
            { url: `${origin}/inbox/42`, expected: `${origin}/inbox/42` },
            {
                url: `${origin}/inbox/42?tab=chat#item`,
                expected: `${origin}/inbox/42?tab=chat#item`,
            },
        ];
        for (const item of accepted) {
            harness.dispatch({ type: "notification-click", url: item.url });
            expect(handler).toHaveBeenLastCalledWith(item.expected);
        }
        expect(handler).toHaveBeenCalledTimes(accepted.length);

        const rejected: unknown[] = [
            "inbox/42",
            "//evil.example/steal",
            "https://evil.example/steal",
            "http://evil.example/steal",
            "javascript:alert(1)",
            "data:text/html,hello",
            " /inbox/42",
            "",
            42,
            null,
        ];
        for (const url of rejected) {
            harness.dispatch({ type: "notification-click", url });
        }
        expect(handler).toHaveBeenCalledTimes(accepted.length);
    });

    it("returns a no-op unsubscribe without a message source", () => {
        const handler = vi.fn();
        const stop = onNotificationClick(handler, null);
        expect(() => stop()).not.toThrow();
        expect(handler).not.toHaveBeenCalled();
    });
});

describe("onSubscriptionChanged", () => {
    it("calls the handler on subscription changes and ignores unrelated messages", () => {
        const harness = fakeSource();
        const handler = vi.fn();
        const stop = onSubscriptionChanged(handler, harness.source);

        harness.dispatch({ type: "subscription-changed" });
        expect(handler).toHaveBeenCalledOnce();

        harness.dispatch({ type: "notification-click", url: "/orgs/org-1/inbox/conv-1" });
        harness.dispatch({ type: "notification-templates", version: 1 });
        harness.dispatch(null);
        expect(handler).toHaveBeenCalledOnce();

        stop();
        harness.dispatch({ type: "subscription-changed" });
        expect(handler).toHaveBeenCalledOnce();
    });

    it("keeps click and subscription listeners independent", () => {
        const harness = fakeSource();
        const click = vi.fn();
        const changed = vi.fn();
        const stopClick = onNotificationClick(click, harness.source);
        const stopChanged = onSubscriptionChanged(changed, harness.source);

        harness.dispatch({ type: "notification-click", url: "/orgs/org-1/inbox/conv-1" });
        harness.dispatch({ type: "subscription-changed" });
        expect(click).toHaveBeenCalledOnce();
        expect(changed).toHaveBeenCalledOnce();

        stopClick();
        harness.dispatch({ type: "subscription-changed" });
        expect(click).toHaveBeenCalledOnce();
        expect(changed).toHaveBeenCalledTimes(2);
        stopChanged();
    });
});
