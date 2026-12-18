import { expect, type Page } from "@playwright/test";

export interface TestConversationTab {
    newConversation(): Promise<void>;
}

export interface SeededConversationAgent {
    agent: { id: string };
    orgToken: string;
}

export async function newTestConversation(
    page: Page,
    testTab: TestConversationTab,
): Promise<string> {
    const createdPromise = page.waitForResponse(
        (response) =>
            response.request().method() === "POST" &&
            response.url().includes("/test-chat") &&
            response.status() === 201,
        { timeout: 30_000 },
    );
    await testTab.newConversation();
    const body = (await (await createdPromise).json()) as { id: string };
    return body.id;
}

export async function sendCustomerMessageViaApi(
    baseUrl: string,
    orgId: string,
    seeded: SeededConversationAgent,
    conversationId: string,
    text: string,
): Promise<void> {
    const form = new FormData();
    form.set("text", text);
    const response = await fetch(
        `${baseUrl}/admin/v1/orgs/${orgId}/agents/${seeded.agent.id}/test-chat/${conversationId}/messages`,
        {
            method: "POST",
            headers: { authorization: `Bearer ${seeded.orgToken}` },
            body: form,
            signal: AbortSignal.timeout(60_000),
        },
    );
    const streamed = await response.text();
    expect(response.status, streamed).toBe(200);
}
