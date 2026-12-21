import type { Page } from "@playwright/test";

export type BotStreamResource = {
    kind: string;
    ref: string;
    title: string;
    subtitle?: string;
    meta?: string;
    urgent?: boolean;
};

export type BotStreamFixtureEvent =
    | {
          type: "message.start";
          threadId?: string;
          turnId: string;
          messageId: string;
      }
    | { type: "message.text"; delta: string }
    | { type: "ui.request"; callId: string; actions: unknown[] }
    | { type: "tray.update"; threadId: string; items: unknown[] }
    | {
          type: "message.end";
          turnId: string;
          state?: string;
          reason?: string | null;
          resources?: BotStreamResource[];
      }
    | { type: "error"; code: string; message: string };

function frame(event: string, data: unknown): string {
    return `event: ${event}\ndata: ${JSON.stringify(data)}\n\n`;
}

export function botStreamFrames(events: BotStreamFixtureEvent[]): string {
    return events
        .map((event) => {
            switch (event.type) {
                case "message.start":
                    return frame("message.start", {
                        thread_id: event.threadId ?? "",
                        turn_id: event.turnId,
                        message_id: event.messageId,
                    });
                case "message.text":
                    return frame("message.text", { delta: event.delta });
                case "ui.request":
                    return frame("ui.request", {
                        call_id: event.callId,
                        actions: event.actions,
                    });
                case "tray.update":
                    return frame("tray.update", {
                        thread_id: event.threadId,
                        items: event.items,
                    });
                case "message.end":
                    return frame("message.end", {
                        turn_id: event.turnId,
                        state: event.state ?? "done",
                        reason: event.reason ?? null,
                        resources: event.resources ?? [],
                    });
                case "error":
                    return frame("error", { code: event.code, message: event.message });
            }
        })
        .join("");
}

export async function installBotMessageStream(
    page: Page,
    events: BotStreamFixtureEvent[],
): Promise<void> {
    const body = botStreamFrames(events);
    await page.route(/\/assistant\/threads\/[^/]+\/messages(?:\?.*)?$/, async (route) => {
        if (route.request().method() !== "POST") {
            await route.fallback();
            return;
        }
        await route.fulfill({
            status: 200,
            headers: {
                "content-type": "text/event-stream",
                "cache-control": "no-cache",
            },
            body,
        });
    });
}
