import { request } from "./client";

export type NotificationPayload = {
    version: number;
    kind: string;
    title: string;
    body: string;
    org_id: string;
    conversation_id: string | null;
    department: string | null;
    channel: string | null;
    url: string;
};

export type NotificationDecision =
    | { notify: false }
    | { notify: true; notification: NotificationPayload };

export function notificationDecisionPath(org: string, seq: number | string): string {
    return `/admin/v1/orgs/${encodeURIComponent(org)}/notifications/events/${encodeURIComponent(String(seq))}`;
}

export async function fetchNotificationDecision(
    org: string,
    seq: number | string,
): Promise<NotificationDecision> {
    const decision = await request<NotificationDecision>(notificationDecisionPath(org, seq));
    if (
        decision !== null &&
        typeof decision === "object" &&
        decision.notify === true &&
        decision.notification !== null &&
        typeof decision.notification === "object"
    ) {
        return { notify: true, notification: decision.notification };
    }
    return { notify: false };
}
