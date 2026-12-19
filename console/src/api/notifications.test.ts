import { afterEach, describe, expect, it, vi } from "vitest";
import { FakeServer, apiError } from "../testing/server";
import { fetchNotificationDecision, notificationDecisionPath } from "./notifications";

afterEach(() => {
    vi.unstubAllGlobals();
});

const ORG = "org_1";

const NOTIFICATION = {
    version: 1,
    kind: "message.created",
    title: "New message",
    body: "Support · WhatsApp",
    org_id: ORG,
    conversation_id: "conv_1",
    department: "Support",
    channel: "whatsapp",
    url: "/orgs/org_1/inbox/conv_1",
};

describe("notification decision path", () => {
    it("encodes the organization and sequence", () => {
        expect(notificationDecisionPath("org/1", 42)).toBe(
            "/admin/v1/orgs/org%2F1/notifications/events/42",
        );
        expect(notificationDecisionPath("org 1", "seq/2")).toBe(
            "/admin/v1/orgs/org%201/notifications/events/seq%2F2",
        );
    });
});

describe("fetchNotificationDecision", () => {
    it("returns notify false when the actor is not a target", async () => {
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/notifications/events/7`, {
                status: 200,
                body: { notify: false },
            })
            ["install"]();

        await expect(fetchNotificationDecision(ORG, 7)).resolves.toEqual({ notify: false });
        const [call] = server["callsFor"]("GET", `/admin/v1/orgs/${ORG}/notifications/events/7`);
        expect(call?.method).toBe("GET");
        expect(call?.["body"]).toBeUndefined();
    });

    it("returns the notification payload when notify is true", async () => {
        const server = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/notifications/events/8`, {
                status: 200,
                body: { notify: true, notification: NOTIFICATION },
            })
            ["install"]();

        await expect(fetchNotificationDecision(ORG, 8)).resolves.toEqual({
            notify: true,
            notification: NOTIFICATION,
        });
        expect(
            server["callsFor"]("GET", `/admin/v1/orgs/${ORG}/notifications/events/8`),
        ).toHaveLength(1);
    });

    it("normalizes an incomplete notify true body to notify false", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/notifications/events/9`, {
                status: 200,
                body: { notify: true },
            })
            ["install"]();

        await expect(fetchNotificationDecision(ORG, 9)).resolves.toEqual({ notify: false });
    });

    it("propagates API errors", async () => {
        new FakeServer()
            .respond(
                "GET",
                `/admin/v1/orgs/${ORG}/notifications/events/10`,
                apiError(403, "forbidden", "forbidden"),
            )
            ["install"]();

        await expect(fetchNotificationDecision(ORG, 10)).rejects.toMatchObject({
            status: 403,
            code: "forbidden",
        });
    });
});
