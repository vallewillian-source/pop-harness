import { randomUUID } from "node:crypto";
import { expect, test, type E2eOrg } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    createAgent,
    createDepartment,
    createIntegration,
    createOrg,
    createOrgToken,
    type JsonRecord,
} from "../harness/seed";
import { ShellPage } from "../pages/shell";
import { InboxPage } from "../pages/inbox";
import { TestTabPage } from "../pages/test-tab";

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

async function seedAgent(org: E2eOrg): Promise<JsonRecord> {
    const suffix = uniquePart();
    const department = await createDepartment(org.api, org.token, org.id, { name: `Support ${suffix}` });
    return createAgent(org.api, org.token, org.id, {
        name: `Foundation Agent ${suffix}`,
        slug: `e2e-agent-${suffix}`,
        departmentId: department.id,
    });
}

test("[foundation] global token signs in on the token screen @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    await tokenLogin(page, harness.globalToken);
    const shell = new ShellPage(page, harness.baseUrl);
    await shell.gotoOrg(org.id);
    await expect(shell.accountButton()).toBeVisible({ timeout: 30_000 });
    await expect.poll(() => page.url(), { timeout: 15_000 }).toContain(`/orgs/${org.id}/`);
});

test("[foundation] human owner session shows the name in the account menu @smoke @human", async ({
    harness,
    org,
    loginAs,
}) => {
    const context = await loginAs("owner", { name: "E2E Owner" });
    const humanPage = await context.newPage();
    const shell = new ShellPage(humanPage, harness.baseUrl);
    await shell.gotoOrg(org.id);
    await expect(shell.accountButtonFor("E2E Owner")).toBeVisible({ timeout: 30_000 });
    await expect(shell.accountButtonFor("E2E Owner")).toHaveAccessibleName(/E2E Owner/);
    await shell.openAccountMenu();
    await expect(shell.menuItem(t("shell.accountSignOut"))).toBeVisible({ timeout: 15_000 });
});

test("[foundation] test tab turn is answered by the llm stub @smoke", async ({
    page,
    harness,
    org,
    llm,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const created = await createOrgToken(org.api, org.token, org.id, { label: "foundation" });
    await tokenLogin(page, created.value);
    const testTab = new TestTabPage(page, harness.baseUrl);
    await testTab.goto(org.id, agent.id);
    await testTab.newConversation();
    const marker = `foundation turn ${uniquePart()}`;
    await testTab.sendMessage(marker);
    await testTab.expectReplyVisible(`Stub reply: ${marker}`, 30_000);
    await expect
        .poll(
            async () => {
                const requests = await llm.requests();
                return requests.some((request) => JSON.stringify(request.messages).includes(marker));
            },
            { timeout: 15_000 },
        )
        .toBe(true);
});

test("[foundation] sink inbound text appears live in the inbox @smoke @whatsapp-sink", async ({
    page,
    harness,
    org,
    sink,
    tokenLogin,
}) => {
    const agent = await seedAgent(org);
    const instance = `e2e-fnd-${uniquePart()}`;
    const integration = await createIntegration(org.api, org.token, org.id, agent.id, {
        kind: "whatsapp",
        config: { evolution_instance_name: instance },
    });
    const paired = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${agent.id}/integrations/${integration.id}/whatsapp/qrcode`,
        {
            method: "POST",
            headers: {
                authorization: `Bearer ${org.token}`,
                "content-type": "application/json",
                "if-match": String(integration.version),
            },
            body: JSON.stringify({}),
            signal: AbortSignal.timeout(60_000),
        },
    );
    const pairedText = await paired.text();
    expect(paired.status, pairedText).toBe(200);
    await sink.open(instance);
    await tokenLogin(page, harness.globalToken);
    const inbox = new InboxPage(page, harness.baseUrl);
    await inbox.goto(org.id);
    await expect(inbox.listRegion()).toBeVisible({ timeout: 30_000 });
    const text = `sink inbound ${uniquePart()}`;
    await expect.poll(() => inbox.preview(text).count(), { timeout: 10_000 }).toBe(0);
    await sink.inbound.text(instance, {
        text,
        jid: "5511000000099@s.whatsapp.net",
        pushName: "Foundation Contact",
    });
    await inbox.expectPreviewVisible(text, 30_000);
});

test("[foundation] isolated harness without model boots and stops @smoke", async ({ isolatedHarness }) => {
    const isolated = await isolatedHarness({ modelsDir: null });
    const health = await fetch(`${isolated.baseUrl}/healthz`, { signal: AbortSignal.timeout(10_000) });
    expect(health.status).toBe(200);
    await health.text();
    const created = await createOrg(isolated.api, isolated.globalToken, {
        name: "Foundation Isolated Org",
        slug: `e2e-fnd-iso-${uniquePart()}`,
        externalTenantId: `tenant-${uniquePart()}`,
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
    await isolated.stop();
    await expect(
        fetch(`${isolated.baseUrl}/healthz`, { signal: AbortSignal.timeout(5_000) }),
    ).rejects.toThrow();
});
