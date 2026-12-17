import type { Locator, Page } from "@playwright/test";
import { t } from "../fixtures/i18n";

export type AgentTabId = "speech" | "knowledge" | "service" | "files" | "test" | "advanced";

export const AGENT_TAB_SEGMENTS: Record<AgentTabId, string> = {
    speech: "instructions",
    knowledge: "knowledge-base",
    service: "atendimento",
    files: "files",
    test: "test-chat",
    advanced: "avancado",
};

const AGENT_TAB_KEYS: Record<AgentTabId, Parameters<typeof t>[0]> = {
    speech: "agentTabs.speech",
    knowledge: "agentTabs.knowledge",
    service: "agentTabs.service",
    files: "agentTabs.files",
    test: "agentTabs.test",
    advanced: "agentTabs.advanced",
};

export function agentTabPath(orgId: string, agentId: string, tab: AgentTabId): string {
    return `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}/${AGENT_TAB_SEGMENTS[tab]}`;
}

export class AgentPage {
    readonly page: Page;
    readonly baseUrl: string;

    constructor(page: Page, baseUrl: string) {
        this.page = page;
        this.baseUrl = baseUrl;
    }

    async goto(orgId: string, agentId: string, tab: AgentTabId = "speech"): Promise<void> {
        await this.page.goto(`${this.baseUrl}${agentTabPath(orgId, agentId, tab)}`);
    }

    tabLink(tab: AgentTabId): Locator {
        return this.page.getByRole("tab", { name: t(AGENT_TAB_KEYS[tab]) });
    }

    async openTab(tab: AgentTabId): Promise<void> {
        await this.tabLink(tab).click();
    }
}
