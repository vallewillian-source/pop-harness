const DEFAULT_URL = "/";

function targetUrl(data) {
    const value = data && typeof data.url === "string" ? data.url : DEFAULT_URL;
    try {
        const parsed = new URL(value, self.location.origin);
        if (parsed.origin !== self.location.origin) return self.location.origin + DEFAULT_URL;
        return parsed.href;
    } catch {
        return self.location.origin + DEFAULT_URL;
    }
}

self.addEventListener("install", () => {
    self.skipWaiting();
});

self.addEventListener("activate", (event) => {
    event.waitUntil(self.clients.claim());
});

self.addEventListener("push", (event) => {
    let payload = {};
    try {
        payload = event.data ? event.data.json() : {};
    } catch {
        payload = {};
    }
    const title = typeof payload.title === "string" ? payload.title : "POP Console";
    const body = typeof payload.body === "string" ? payload.body : "";
    const conversation = typeof payload.conversation_id === "string" ? payload.conversation_id : null;
    const options = {
        body,
        icon: "/icons/icon-192.png",
        badge: "/icons/icon-192.png",
        tag: conversation === null ? undefined : `conversation:${conversation}`,
        renotify: conversation !== null,
        data: { url: targetUrl(payload) },
    };
    event.waitUntil(self.registration.showNotification(title, options));
});

self.addEventListener("notificationclick", (event) => {
    event.notification.close();
    const target = targetUrl(event.notification.data);
    event.waitUntil(
        (async () => {
            const windows = await self.clients.matchAll({
                type: "window",
                includeUncontrolled: true,
            });
            for (const client of windows) {
                if (client.url === target) {
                    return client.focus();
                }
            }
            const sameOrigin = windows.find((client) => {
                try {
                    return new URL(client.url).origin === self.location.origin;
                } catch {
                    return false;
                }
            });
            if (sameOrigin) {
                await sameOrigin.focus();
                if (typeof sameOrigin.navigate === "function") {
                    return sameOrigin.navigate(target);
                }
                return undefined;
            }
            return self.clients.openWindow(target);
        })(),
    );
});
