import { randomUUID } from "node:crypto";
import type { Page } from "@playwright/test";
import { expect, test, type E2eOrg } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    addSnippet,
    createAgent,
    createDepartment,
    createKnowledgeGroup,
    createOrg,
    linkGroup,
    type JsonRecord,
} from "../harness/seed";
import { KnowledgeLibraryPage } from "../pages/knowledge";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface GroupRecord {
    id: string;
    name: string;
    agents?: string[];
}

interface ItemRecord {
    id: string;
    title: string;
    content: string;
}

async function seedAgent(org: E2eOrg): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `KB Support ${suffix}`,
    });
    return createAgent(org.api, org.token, org.id, {
        name: `KB Agent ${suffix}`,
        slug: `e2e-kb-${suffix}`,
        departmentId: department.id,
    });
}

async function listGroups(org: E2eOrg): Promise<GroupRecord[]> {
    const body = await org.api.request<{ items: GroupRecord[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/knowledge?limit=200`,
        org.token,
    );
    return body.items;
}

async function listItems(org: E2eOrg, groupId: string): Promise<ItemRecord[]> {
    const body = await org.api.request<{ items: ItemRecord[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/knowledge/${groupId}/items?limit=200`,
        org.token,
    );
    return body.items;
}

async function groupAgents(org: E2eOrg, groupId: string): Promise<string[]> {
    const shown = await org.api.request<GroupRecord>(
        "GET",
        `/admin/v1/orgs/${org.id}/knowledge/${groupId}`,
        org.token,
    );
    return shown.agents ?? [];
}

async function tokenLoginOn(page: Page, baseUrl: string, token: string): Promise<void> {
    await page.goto(`${baseUrl}/login/token`);
    await page.getByLabel(t("login.tokenInstallLabel")).fill(token);
    await page.getByRole("button", { name: t("login.tokenSubmit") }).click();
    await expect(
        page.getByRole("heading", { name: t("login.tokenScreenTitle") }),
    ).toBeHidden({ timeout: 30_000 });
    await expect.poll(() => page.url(), { timeout: 30_000 }).toContain("/orgs/");
}

test("[KB-01] creates a group and snippet in the library, edits and deletes the snippet @smoke", async ({
    page,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const groupName = `KB01 group ${suffix}`;
    const snippetTitle = `KB01 snippet ${suffix}`;
    const content = `KB01 answer ${suffix} says visits start at nine in the morning.`;
    const edited = `KB01 edited ${suffix} says visits now start at eight in the morning.`;
    await tokenLogin(page, org.token);
    const library = new KnowledgeLibraryPage(page, org.api.baseUrl);
    await library.gotoKnowledge(org.id);
    await library.createGroup(groupName, `KB01 description ${suffix}`);
    await expect
        .poll(
            async () => {
                const groups = await listGroups(org);
                return groups.find((group) => group.name === groupName)?.id ?? "";
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    const groupId = (await listGroups(org)).find((group) => group.name === groupName)!.id;
    await library.createSnippet(snippetTitle, content);
    await expect
        .poll(
            async () => {
                const items = await listItems(org, groupId);
                return items.some(
                    (item) => item.title === snippetTitle && item.content === content,
                );
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await library.editSnippet(snippetTitle, edited);
    await expect
        .poll(
            async () => {
                const items = await listItems(org, groupId);
                return items.some((item) => item.content === edited);
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await library.deleteSnippet(snippetTitle);
    await expect
        .poll(
            async () => {
                const items = await listItems(org, groupId);
                return items.length;
            },
            { timeout: 30_000 },
        )
        .toBe(0);
});

test("[KB-02] links and unlinks a group to an assistant from the library", async ({
    page,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const agent = await seedAgent(org);
    const agentName = String(agent.name);
    const group = await createKnowledgeGroup(org.api, org.token, org.id, {
        name: `KB02 group ${suffix}`,
        description: `KB02 description ${suffix}`,
    });
    await addSnippet(org.api, org.token, org.id, group.id, {
        title: `KB02 snippet ${suffix}`,
        content: `KB02 linked answer ${suffix} for the assistant search.`,
    });
    await tokenLogin(page, org.token);
    const library = new KnowledgeLibraryPage(page, org.api.baseUrl);
    await library.gotoKnowledge(org.id);
    await library.selectGroupBySearch(String(group.name));
    await expect(page.getByText(t("library.usedByNone"))).toBeVisible({ timeout: 30_000 });
    await library.setGroupLink(agentName, true);
    await expect
        .poll(async () => (await groupAgents(org, group.id)).includes(agent.id), {
            timeout: 30_000,
        })
        .toBe(true);
    await expect.poll(() => page.getByText(t("library.usedByNone")).count(), {
        timeout: 30_000,
    }).toBe(0);
    await library.setGroupLink(agentName, false);
    await expect
        .poll(async () => (await groupAgents(org, group.id)).includes(agent.id), {
            timeout: 30_000,
        })
        .toBe(false);
    await expect(page.getByText(t("library.usedByNone"))).toBeVisible({ timeout: 30_000 });
});

test("[KB-03] uploads a text file into a new group with a snippet", async ({
    page,
    org,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const fileBase = `kb-upload-${suffix}`;
    const sentence = `KB03 uploaded answer ${suffix} with unique wording for search.`;
    await tokenLogin(page, org.token);
    const library = new KnowledgeLibraryPage(page, org.api.baseUrl);
    await library.gotoKnowledge(org.id);
    await library.uploadTextFile(`${fileBase}.txt`, sentence);
    await expect
        .poll(
            async () => {
                const groups = await listGroups(org);
                return groups.find((group) => group.name === fileBase)?.id ?? "";
            },
            { timeout: 30_000 },
        )
        .not.toBe("");
    const groupId = (await listGroups(org)).find((group) => group.name === fileBase)!.id;
    await expect
        .poll(
            async () => {
                const items = await listItems(org, groupId);
                return items.some((item) => item.content.includes(sentence));
            },
            { timeout: 30_000 },
        )
        .toBe(true);
    await library.selectGroupBySearch(fileBase);
    await expect(page.getByText(sentence).first()).toBeVisible({ timeout: 30_000 });
});

test("[KB-04] reindexes on the main harness and shows the technical index in advanced mode", async ({
    page,
    org,
    prefs,
    tokenLogin,
}) => {
    const suffix = uniquePart();
    const agent = await seedAgent(org);
    const group = await createKnowledgeGroup(org.api, org.token, org.id, {
        name: `KB04 group ${suffix}`,
    });
    await addSnippet(org.api, org.token, org.id, group.id, {
        title: `KB04 snippet ${suffix}`,
        content: `KB04 reindex answer ${suffix} for the assistant search index.`,
    });
    await linkGroup(org.api, org.token, org.id, agent.id, group.id);
    await prefs(page.context(), { mode: "advanced" });
    await tokenLogin(page, org.token);
    const library = new KnowledgeLibraryPage(page, org.api.baseUrl);
    await library.gotoKnowledge(org.id);
    await expect(library.technicalIndexTag()).toBeVisible({ timeout: 30_000 });
    const summaryTemplate = t("library.technicalSummary", { snippets: 0, groups: 0 });
    const summaryPattern = new RegExp(
        summaryTemplate.replace(/[.*+?^${}()|[\]\\]/g, "\\$&").replace(/0/g, "\\d+"),
    );
    await expect(page.getByText(summaryPattern)).toBeVisible({ timeout: 30_000 });
    await library.reindexAll();
});

test("[KB-04] shows the search not ready banner on a model-less isolated harness", async ({
    page,
    isolatedHarness,
}) => {
    const isolated = await isolatedHarness({ modelsDir: null });
    const suffix = uniquePart();
    const created = await createOrg(isolated.api, isolated.globalToken, {
        name: `KB04 isolated org ${suffix}`,
        slug: `e2e-kb04-iso-${suffix}`,
        externalTenantId: `e2e-kb04-iso-${suffix}`,
    });
    interface CapabilitiesBody {
        search: { ready: boolean };
    }
    const capabilities = await isolated.api.request<CapabilitiesBody>(
        "GET",
        `/admin/v1/orgs/${created.id}/capabilities`,
        isolated.globalToken,
    );
    expect(capabilities.search.ready).toBe(false);
    const group = await createKnowledgeGroup(
        isolated.api,
        isolated.globalToken,
        created.id,
        { name: `KB04 isolated group ${suffix}` },
    );
    await addSnippet(isolated.api, isolated.globalToken, created.id, group.id, {
        title: `KB04 isolated snippet ${suffix}`,
        content: `KB04 isolated answer ${suffix} saved without the search model.`,
    });
    await tokenLoginOn(page, isolated.baseUrl, isolated.globalToken);
    const library = new KnowledgeLibraryPage(page, isolated.baseUrl);
    await library.gotoKnowledge(created.id);
    await expect(library.searchNotReadyTitle()).toBeVisible({ timeout: 30_000 });
    await expect(library.searchNotReadyBody()).toBeVisible({ timeout: 30_000 });
    await isolated.stop();
    await expect(
        fetch(`${isolated.baseUrl}/healthz`, { signal: AbortSignal.timeout(5_000) }),
    ).rejects.toThrow();
});
