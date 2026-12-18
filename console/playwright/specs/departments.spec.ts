import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import { expect, test, type E2eHarness } from "../fixtures";
import { t } from "../fixtures/i18n";
import type { ApiClient } from "../harness/api";
import {
    createAgent,
    createDepartment,
    createOrg,
    createOrgToken,
    type JsonRecord,
} from "../harness/seed";
import { ConversationPage } from "../pages/conversation";
import { TeamPage } from "../pages/departments";
import { TestTabPage } from "../pages/test-tab";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface FreshOrg {
    id: string;
    name: string;
}

async function freshOrg(api: ApiClient, harness: E2eHarness): Promise<FreshOrg> {
    const suffix = uniquePart();
    const created = await createOrg(api, harness.globalToken, {
        name: `E2E departments org ${suffix}`,
        slug: `e2e-dept-${suffix}`,
        externalTenantId: `e2e-dept-${suffix}`,
    });
    return { id: created.id, name: created.name ?? `E2E departments org ${suffix}` };
}

interface DepartmentRecord {
    id: string;
    name: string;
    status: string;
}

async function listDepartments(
    api: ApiClient,
    token: string,
    orgId: string,
): Promise<DepartmentRecord[]> {
    const body = await api.request<{ items: DepartmentRecord[] }>(
        "GET",
        `/admin/v1/orgs/${orgId}/departments?limit=200`,
        token,
    );
    return body.items;
}

function transferToolsBody(agentName: string): Record<string, unknown> {
    return {
        structured: {
            identity: { name: agentName, role: "", company: "", company_description: "" },
            principles: [],
            scope: { does: "", does_not: "", handoff: { department_id: "", reasons: [] } },
            flow_steps: [],
            tone: {
                language: "en",
                style: "professional",
                emoji_policy: "moderate",
                format: "simple_lists",
                extra_restrictions: "",
            },
            tools: ["consultar_base", "buscar_produto", "enviar_arquivo", "transferir"].map(
                (name) => ({ name, enabled: true, when_to_use: "" }),
            ),
            extra_instructions: "",
        },
    };
}

async function newTestConversation(page: Page, testTab: TestTabPage): Promise<string> {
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

test("[DEPT-01] create, edit, deactivate and delete a department from the team screen", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    await tokenLogin(page, harness.globalToken);
    const team = new TeamPage(page, harness.baseUrl);
    await team.goto(org.id);
    await expect(team.emptyTitle()).toBeVisible({ timeout: 30_000 });
    await expect(team.createFirstButton()).toBeVisible({ timeout: 15_000 });

    const suffix = uniquePart();
    const name = `Support Dept ${suffix}`;
    const description = `First description ${suffix}`;
    await team.createDepartment(name, description);
    await expect(team.row(name).getByText(description)).toBeVisible({ timeout: 15_000 });
    await expect(team.row(name).getByText(t("team.statusActive"))).toBeVisible({ timeout: 15_000 });

    await expect
        .poll(
            async () => {
                const items = await listDepartments(api, harness.globalToken, org.id);
                return items.some((item) => item.name === name && item.status === "active");
            },
            { timeout: 30_000 },
        )
        .toBe(true);

    const renamed = `People Dept ${suffix}`;
    const renamedDescription = `Second description ${suffix}`;
    await team.editDepartment(name, renamed, renamedDescription);
    await expect(team.row(renamed).getByText(renamedDescription)).toBeVisible({ timeout: 15_000 });
    await expect
        .poll(
            async () => {
                const items = await listDepartments(api, harness.globalToken, org.id);
                return items.some((item) => item.name === renamed);
            },
            { timeout: 30_000 },
        )
        .toBe(true);

    await team.deactivateDepartment(renamed);
    await expect.poll(() => team.row(renamed).count(), { timeout: 30_000 }).toBe(0);
    await expect
        .poll(
            async () => {
                const items = await listDepartments(api, harness.globalToken, org.id);
                return items.find((item) => item.name === renamed)?.status ?? "";
            },
            { timeout: 30_000 },
        )
        .toBe("inactive");

    await team.setStatusFilter(t("team.statusInactivePlural"));
    await expect(team.row(renamed).getByText(t("team.statusInactive"))).toBeVisible({
        timeout: 15_000,
    });
    await team.deleteDepartment(renamed);
    await expect.poll(() => team.row(renamed).count(), { timeout: 30_000 }).toBe(0);
    await expect
        .poll(
            async () => {
                const items = await listDepartments(api, harness.globalToken, org.id);
                return items.some((item) => item.name === renamed);
            },
            { timeout: 30_000 },
        )
        .toBe(false);
});

test("[DEPT-02] department avatar tone matches across team list, rail and conversation header", async ({
    page,
    api,
    harness,
    tokenLogin,
}) => {
    const org = await freshOrg(api, harness);
    const suffix = uniquePart();
    const departmentName = `Tone Dept ${suffix}`;
    const department = await createDepartment(api, harness.globalToken, org.id, {
        name: departmentName,
    });
    const agentName = `Tone Agent ${suffix}`;
    const agent: JsonRecord = await createAgent(api, harness.globalToken, org.id, {
        name: agentName,
        slug: `e2e-dept-tone-${suffix}`,
        departmentId: department.id,
        handoffDepartmentId: department.id,
    });
    await api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        harness.globalToken,
        transferToolsBody(agentName),
    );
    const created = await createOrgToken(api, harness.globalToken, org.id, {
        label: `dept-tone-${suffix}`,
    });

    await tokenLogin(page, created.value);
    const testTab = new TestTabPage(page, harness.baseUrl);
    await testTab.goto(org.id, agent.id);
    const conversationId = await newTestConversation(page, testTab);
    await testTab.sendMessage(`E2E:TRANSFER tone check ${suffix}`);
    await expect(page.getByText(t("testChat.transferredTitle"))).toBeVisible({ timeout: 30_000 });

    const team = new TeamPage(page, harness.baseUrl);
    await team.goto(org.id);
    const listTone = await team.rowTone(departmentName);
    expect(listTone).not.toBe("");

    const railTone = await team.railTone(departmentName);
    expect(railTone).toBe(listTone);

    const conversation = new ConversationPage(page, harness.baseUrl);
    await conversation.goto(org.id, conversationId);
    const headerTone = await team.conversationHeaderTone();
    expect(headerTone).toBe(listTone);
});
