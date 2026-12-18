import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";
import type { Page } from "@playwright/test";
import { expect, test, type E2eOrg } from "../fixtures";
import { t } from "../fixtures/i18n";
import {
    createAgent,
    createDepartment,
    createOrgToken,
    setDepartmentMembers,
    type JsonRecord,
} from "../harness/seed";
import {
    AVATAR_COLORS,
    AgentIdentityPage,
    avatarColorLabel,
    type AvatarColorKey,
} from "../pages/agent-identity";
import { TestTabPage } from "../pages/test-tab";

const ASSETS_DIR = join(dirname(fileURLToPath(import.meta.url)), "..", "assets");

const JPEG_8X8 = Buffer.from(
    "/9j/4AAQSkZJRgABAQAAAQABAAD/2wBDAAQDAwMDAgQDAwMEBAQFBgoGBgUFBgwICQcKDgwPDg4MDQ0PERYTDxAVEQ0NExoTFRcYGRkZDxIbHRsYHRYYGRj/2wBDAQQEBAYFBgsGBgsYEA0QGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBgYGBj/wAARCAAIAAgDASIAAhEBAxEB/8QAHwAAAQUBAQEBAQEAAAAAAAAAAAECAwQFBgcICQoL/8QAtRAAAgEDAwIEAwUFBAQAAAF9AQIDAAQRBRIhMUEGE1FhByJxFDKBkaEII0KxwRVS0fAkM2JyggkKFhcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/8QAHwEAAwEBAQEBAQEBAQAAAAAAAAECAwQFBgcICQoL/8QAtREAAgECBAQDBAcFBAQAAQJ3AAECAxEEBSExBhJBUQdhcRMiMoEIFEKRobHBCSMzUvAVYnLRChYkNOEl8RcYGRolJicoKSo0NTY3ODk6Q0RFRkdISUpTVFVWV1hZWmNkZWZnaGlqc3R1dnd4eXqDhIWGh4iJipKTlJWWl5iZmqKjpKWmp6ipqrKztLW2t7i5usLDxMXGx8jJytLT1NXW19jZ2uHi4+Tl5ufo6erx8vP09fb3+Pn6/9oADAMBAAIRAxEAPwDyeiiiv2w/Oz//2Q==",
    "base64",
);

const SWATCH_HEX: Record<AvatarColorKey, string> = {
    blue: "#3b82f6",
    cyan: "#06b6d4",
    teal: "#14b8a6",
    emerald: "#34d399",
    amber: "#f5a623",
    orange: "#fb923c",
    rose: "#f472b6",
    indigo: "#818cf8",
};

function uniquePart(): string {
    return randomUUID().slice(0, 8);
}

interface Seeded {
    agent: JsonRecord;
    agentName: string;
    operatorSub: string;
    operatorName: string;
    orgToken: string;
}

async function seedAgent(org: E2eOrg): Promise<Seeded> {
    const suffix = uniquePart();
    const operatorSub = `usr_agt_${suffix}`;
    const department = await createDepartment(org.api, org.token, org.id, {
        name: `Identity ${suffix}`,
    });
    await setDepartmentMembers(org.api, org.token, org.id, department.id, [
        `user:${operatorSub}`,
    ]);
    const agentName = `Identity Agent ${suffix}`;
    const agent = await createAgent(org.api, org.token, org.id, {
        name: agentName,
        slug: `e2e-agt-${suffix}`,
        departmentId: department.id,
    });
    await org.api.request(
        "POST",
        `/admin/v1/orgs/${org.id}/agents/${agent.id}/instructions`,
        org.token,
        {
            structured: {
                identity: {
                    name: agentName,
                    role: "Support assistant",
                    company: "",
                    company_description: "",
                },
                principles: [],
                scope: {
                    does: "",
                    does_not: "",
                    handoff: { department_id: "", reasons: [] },
                },
                flow_steps: [],
                tone: {
                    language: "en",
                    style: "professional",
                    emoji_policy: "moderate",
                    format: "simple_lists",
                    extra_restrictions: "",
                },
                tools: [],
                extra_instructions: "",
            },
        },
    );
    const created = await createOrgToken(org.api, org.token, org.id, {
        label: `agt-${suffix}`,
    });
    return {
        agent,
        agentName,
        operatorSub,
        operatorName: `E2E Operator ${suffix}`,
        orgToken: created.value,
    };
}

interface AgentRecord extends JsonRecord {
    avatar_version?: string | null;
    avatar_border_color?: string | null;
}

async function getAgent(org: E2eOrg, agentId: string): Promise<AgentRecord> {
    return org.api.request<AgentRecord>(
        "GET",
        `/admin/v1/orgs/${org.id}/agents/${agentId}`,
        org.token,
    );
}

interface InstructionsRecord {
    version: number;
    structured: {
        identity: { name: string; role: string };
        tone: { style: string; language: string };
    };
}

async function getInstructions(
    org: E2eOrg,
    agentId: string,
): Promise<InstructionsRecord> {
    return org.api.request<InstructionsRecord>(
        "GET",
        `/admin/v1/orgs/${org.id}/agents/${agentId}/instructions/current`,
        org.token,
    );
}

async function expectBorderColor(
    org: E2eOrg,
    agentId: string,
    expected: string,
): Promise<void> {
    await expect
        .poll(async () => (await getAgent(org, agentId)).avatar_border_color, {
            timeout: 30_000,
        })
        .toBe(expected);
}

async function fetchAvatarBytes(
    org: E2eOrg,
    harness: { baseUrl: string },
    agentId: string,
    version: string,
): Promise<{ status: number; contentType: string; size: number }> {
    const response = await fetch(
        `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${agentId}/avatar?v=${encodeURIComponent(version)}`,
        {
            headers: { authorization: `Bearer ${org.token}` },
            signal: AbortSignal.timeout(60_000),
        },
    );
    const bytes = await response.arrayBuffer();
    return {
        status: response.status,
        contentType: response.headers.get("content-type") ?? "",
        size: bytes.byteLength,
    };
}

type TokenLogin = (page: Page, token: string) => Promise<void>;

async function openEditor(
    page: Page,
    harness: { baseUrl: string },
    org: E2eOrg,
    tokenLogin: TokenLogin,
    seeded: Seeded,
): Promise<AgentIdentityPage> {
    await tokenLogin(page, seeded.orgToken);
    const identity = new AgentIdentityPage(page, harness.baseUrl);
    await identity.goto(org.id, seeded.agent.id, "speech");
    await expect(identity.editAvatarButton(seeded.agentName)).toBeVisible({
        timeout: 30_000,
    });
    return identity;
}

async function uploadAndSave(
    identity: AgentIdentityPage,
    agentName: string,
    file: { name: string; mimeType: string; buffer: Buffer },
    color?: AvatarColorKey,
): Promise<void> {
    await identity.openAvatarEditor(agentName);
    await identity.chooseImage(file);
    await identity.expectPreviewPhoto();
    if (color !== undefined) {
        await identity.colorRadio(color).click();
        await expect(identity.colorRadio(color)).toHaveAttribute("aria-checked", "true");
    }
    await identity.saveAvatarButton().click();
    await identity.expectDialogHidden();
}

function pngFile(): { name: string; mimeType: string; buffer: Buffer } {
    return {
        name: "avatar.png",
        mimeType: "image/png",
        buffer: readFileSync(join(ASSETS_DIR, "tiny.png")),
    };
}

function jpegFile(): { name: string; mimeType: string; buffer: Buffer } {
    return { name: "photo.jpg", mimeType: "image/jpeg", buffer: JPEG_8X8 };
}

function webpFile(): { name: string; mimeType: string; buffer: Buffer } {
    return {
        name: "avatar.webp",
        mimeType: "image/webp",
        buffer: readFileSync(join(ASSETS_DIR, "tiny.webp")),
    };
}

async function expectUploadedAvatar(
    org: E2eOrg,
    harness: { baseUrl: string },
    agentId: string,
): Promise<string> {
    const record = await getAgent(org, agentId);
    expect(typeof record.avatar_version).toBe("string");
    const version = record.avatar_version as string;
    expect(version).not.toBe("");
    const fetched = await fetchAvatarBytes(org, harness, agentId, version);
    expect(fetched.status).toBe(200);
    expect(fetched.contentType.startsWith("image/")).toBe(true);
    expect(fetched.size).toBeGreaterThan(0);
    return version;
}

test("[AGT-01] uploads a PNG avatar with preview and saves it @smoke", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const identity = await openEditor(page, harness, org, tokenLogin, seeded);
    await identity.expectHeaderInitials(seeded.agentName);

    await identity.openAvatarEditor(seeded.agentName);
    await expect(identity.avatarDialog().getByText(t("agentAvatar.dropzoneHint"))).toBeVisible();
    await expect(identity.colorRadio("blue")).toHaveAttribute("aria-checked", "true");
    await expect(identity.saveAvatarButton()).toBeDisabled();

    await identity.chooseImage(pngFile());
    await identity.expectPreviewPhoto();
    await expect(identity.saveAvatarButton()).toBeEnabled();
    await identity.saveAvatarButton().click();
    await identity.expectDialogHidden();

    await expectUploadedAvatar(org, harness, seeded.agent.id);
    await identity.expectHeaderPhoto(seeded.agentName);
});

test("[AGT-02] accepts a JPEG avatar upload", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const identity = await openEditor(page, harness, org, tokenLogin, seeded);
    await uploadAndSave(identity, seeded.agentName, jpegFile());
    await expectUploadedAvatar(org, harness, seeded.agent.id);
    await identity.expectHeaderPhoto(seeded.agentName);
});

test("[AGT-02] accepts a WebP avatar upload", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const identity = await openEditor(page, harness, org, tokenLogin, seeded);
    await uploadAndSave(identity, seeded.agentName, webpFile());
    await expectUploadedAvatar(org, harness, seeded.agent.id);
    await identity.expectHeaderPhoto(seeded.agentName);
});

test("[AGT-02] refuses a wrong-type avatar file", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const identity = await openEditor(page, harness, org, tokenLogin, seeded);
    await identity.openAvatarEditor(seeded.agentName);
    await identity.chooseImage({
        name: "notes.txt",
        mimeType: "text/plain",
        buffer: Buffer.from("plain text notes"),
    });
    await expect(identity.imageTypeError()).toBeVisible({ timeout: 15_000 });
    await expect(identity.saveAvatarButton()).toBeDisabled();
    expect(await identity.dialogPreviewHasPhoto()).toBe(false);
    await identity.cancelAvatarButton().click();
    await identity.expectDialogHidden();
    const record = await getAgent(org, seeded.agent.id);
    expect(record.avatar_version ?? null).toBeNull();
});

test("[AGT-02] refuses an oversize avatar file", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const identity = await openEditor(page, harness, org, tokenLogin, seeded);
    await identity.openAvatarEditor(seeded.agentName);
    await identity.chooseImage({
        name: "huge.png",
        mimeType: "image/png",
        buffer: Buffer.alloc(5 * 1024 * 1024 + 1),
    });
    await expect(identity.imageSizeError()).toBeVisible({ timeout: 15_000 });
    await expect(identity.saveAvatarButton()).toBeDisabled();
    expect(await identity.dialogPreviewHasPhoto()).toBe(false);
    await identity.cancelAvatarButton().click();
    await identity.expectDialogHidden();
    const record = await getAgent(org, seeded.agent.id);
    expect(record.avatar_version ?? null).toBeNull();
});

test("[AGT-03] saves all eight border colors", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const identity = await openEditor(page, harness, org, tokenLogin, seeded);
    await uploadAndSave(identity, seeded.agentName, pngFile());
    await expectUploadedAvatar(org, harness, seeded.agent.id);

    const order: AvatarColorKey[] = [
        "cyan",
        "teal",
        "emerald",
        "amber",
        "orange",
        "rose",
        "indigo",
        "blue",
    ];
    for (const color of order) {
        await identity.openAvatarEditor(seeded.agentName);
        await expect(identity.colorPicker().locator('[role="radio"]')).toHaveCount(
            AVATAR_COLORS.length,
        );
        for (const item of AVATAR_COLORS) {
            expect(await identity.swatchRingToken(item.key)).toBe(SWATCH_HEX[item.key]);
            expect(avatarColorLabel(item.key)).not.toBe("");
        }
        await identity.colorRadio(color).click();
        await expect(identity.colorRadio(color)).toHaveAttribute("aria-checked", "true");
        await identity.saveAvatarButton().click();
        await identity.expectDialogHidden();
        await expectBorderColor(org, seeded.agent.id, color);
    }
});

test("[AGT-04] saves identity fields and confirms them after reload via the API", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    await tokenLogin(page, seeded.orgToken);
    const identity = new AgentIdentityPage(page, harness.baseUrl);
    await identity.goto(org.id, seeded.agent.id, "speech");
    await expect(identity.identityNameInput()).toBeVisible({ timeout: 30_000 });
    await expect(identity.identityNameInput()).toHaveValue(seeded.agentName);

    const suffix = uniquePart();
    const newName = `Renamed Agent ${suffix}`;
    const newRole = `Support specialist ${suffix}`;
    await identity.identityNameInput().fill(newName);
    await identity.identityRoleInput().fill(newRole);
    await identity.styleSelect().selectOption({ label: t("instructions.styleFriendly") });
    await expect(identity.saveChangesButton()).toBeEnabled({ timeout: 15_000 });
    const savedPromise = page.waitForResponse(
        (response) =>
            response.request().method() === "PATCH" &&
            response.url().includes("/instructions/current") &&
            response.status() === 200,
        { timeout: 30_000 },
    );
    await identity.saveChangesButton().click();
    await savedPromise;
    await expect(identity.saveChangesButton()).toBeHidden({ timeout: 30_000 });

    await page.reload();
    await expect(identity.identityNameInput()).toHaveValue(newName, { timeout: 30_000 });
    await expect(identity.identityRoleInput()).toHaveValue(newRole);
    await expect(identity.styleSelect()).toHaveValue("friendly");

    const instructions = await getInstructions(org, seeded.agent.id);
    expect(instructions.structured.identity.name).toBe(newName);
    expect(instructions.structured.identity.role).toBe(newRole);
    expect(instructions.structured.tone.style).toBe("friendly");
});

async function newTestConversation(
    page: Page,
    testTab: TestTabPage,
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

async function archiveOtherAgents(
    org: E2eOrg,
    harness: { baseUrl: string },
    exceptAgentId: string,
): Promise<void> {
    const list = await org.api.request<{ items: AgentRecord[] }>(
        "GET",
        `/admin/v1/orgs/${org.id}/agents?limit=200`,
        org.token,
    );
    for (const item of list.items) {
        if (item.id === exceptAgentId || item.status === "archived") {
            continue;
        }
        const response = await fetch(
            `${harness.baseUrl}/admin/v1/orgs/${org.id}/agents/${item.id}`,
            {
                method: "PATCH",
                headers: {
                    authorization: `Bearer ${org.token}`,
                    "content-type": "application/json",
                    "if-match": String(item.version),
                },
                body: JSON.stringify({ status: "archived" }),
                signal: AbortSignal.timeout(60_000),
            },
        );
        const text = await response.text();
        expect(response.status, text).toBe(200);
    }
}

interface LiveSetup {
    identity: AgentIdentityPage;
    seeded: Seeded;
    conversationId: string;
}

async function seedLiveSetup(
    page: Page,
    harness: { baseUrl: string },
    org: E2eOrg,
    tokenLogin: TokenLogin,
): Promise<LiveSetup> {
    const seeded = await seedAgent(org);
    const editor = await openEditor(page, harness, org, tokenLogin, seeded);
    await uploadAndSave(editor, seeded.agentName, pngFile(), "rose");
    await expectBorderColor(org, seeded.agent.id, "rose");
    const testTab = new TestTabPage(page, harness.baseUrl);
    await testTab.goto(org.id, seeded.agent.id);
    const conversationId = await newTestConversation(page, testTab);
    await archiveOtherAgents(org, harness, seeded.agent.id);
    return { identity: editor, seeded, conversationId };
}

interface LiveSurfaces {
    convSide: AgentIdentityPage;
    homeSide: AgentIdentityPage;
    listSide: AgentIdentityPage;
}

async function openLiveSurfaces(
    secondContext: import("@playwright/test").BrowserContext,
    harness: { baseUrl: string },
    org: E2eOrg,
    seeded: Seeded,
    conversationId: string,
): Promise<LiveSurfaces> {
    const convSide = new AgentIdentityPage(
        await secondContext.newPage(),
        harness.baseUrl,
    );
    await convSide.gotoConversation(org.id, conversationId);
    await expect(convSide.rightPanel()).toBeVisible({ timeout: 30_000 });
    await convSide.expectRightPanelPhoto();
    await convSide.expectConversationRing("rose");

    const homeSide = new AgentIdentityPage(
        await secondContext.newPage(),
        harness.baseUrl,
    );
    await homeSide.gotoHome(org.id);
    await expect(homeSide.homeAgentLink(seeded.agentName)).toBeVisible({
        timeout: 30_000,
    });
    await homeSide.expectHomePhoto(seeded.agentName);
    await homeSide.expectHomeRing(seeded.agentName, "rose");

    const listSide = new AgentIdentityPage(
        await secondContext.newPage(),
        harness.baseUrl,
    );
    await listSide.gotoAgentsList(org.id);
    await expect(listSide.page.getByText(seeded.agentName).first()).toBeVisible({
        timeout: 30_000,
    });
    await listSide.expectListPhoto(seeded.agentName);
    await listSide.expectListRing(seeded.agentName, "rose");

    return { convSide, homeSide, listSide };
}

test("[AGT-04] propagates the avatar live to a second context on the open conversation", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
}) => {
    const setup = await seedLiveSetup(page, harness, org, tokenLogin);
    const operatorContext = await loginAs("operator", {
        sub: setup.seeded.operatorSub,
        name: setup.seeded.operatorName,
    });
    const surfaces = await openLiveSurfaces(
        operatorContext,
        harness,
        org,
        setup.seeded,
        setup.conversationId,
    );

    await setup.identity.goto(org.id, setup.seeded.agent.id, "speech");
    await uploadAndSave(setup.identity, setup.seeded.agentName, jpegFile(), "teal");
    await expectBorderColor(org, setup.seeded.agent.id, "teal");

    await surfaces.convSide.expectConversationRing("teal");
    await surfaces.convSide.expectRightPanelPhoto();

    await surfaces.homeSide.gotoHome(org.id);
    await expect(surfaces.homeSide.homeAgentLink(setup.seeded.agentName)).toBeVisible({
        timeout: 30_000,
    });
    await surfaces.homeSide.expectHomeRing(setup.seeded.agentName, "teal");

    await surfaces.listSide.gotoAgentsList(org.id);
    await expect(
        surfaces.listSide.page.getByText(setup.seeded.agentName).first(),
    ).toBeVisible({ timeout: 30_000 });
    await surfaces.listSide.expectListRing(setup.seeded.agentName, "teal");
});

test("[AGT-04] propagates the avatar live to a second context open on Home and the agents list", async ({
    page,
    harness,
    org,
    loginAs,
    tokenLogin,
}) => {
    test.fail();
    const setup = await seedLiveSetup(page, harness, org, tokenLogin);
    const operatorContext = await loginAs("operator", {
        sub: setup.seeded.operatorSub,
        name: setup.seeded.operatorName,
    });
    const surfaces = await openLiveSurfaces(
        operatorContext,
        harness,
        org,
        setup.seeded,
        setup.conversationId,
    );

    await setup.identity.goto(org.id, setup.seeded.agent.id, "speech");
    await uploadAndSave(setup.identity, setup.seeded.agentName, jpegFile(), "teal");
    await expectBorderColor(org, setup.seeded.agent.id, "teal");

    await surfaces.homeSide.expectHomeRing(setup.seeded.agentName, "teal");
    await surfaces.listSide.expectListRing(setup.seeded.agentName, "teal");
});

test("[AGT-05] removes the photo keeping the border and restores the default avatar", async ({
    page,
    harness,
    org,
    tokenLogin,
}) => {
    const seeded = await seedAgent(org);
    const identity = await openEditor(page, harness, org, tokenLogin, seeded);
    await uploadAndSave(identity, seeded.agentName, pngFile(), "amber");
    await expectUploadedAvatar(org, harness, seeded.agent.id);
    await expectBorderColor(org, seeded.agent.id, "amber");

    await identity.openAvatarEditor(seeded.agentName);
    await expect(identity.currentImageMeta()).toBeVisible({ timeout: 15_000 });
    await identity.removeImageButton().click();
    await expect(identity.stagedRemovalNote()).toBeVisible({ timeout: 15_000 });
    await expect
        .poll(() => identity.dialogPreviewHasPhoto(), { timeout: 15_000 })
        .toBe(false);
    await identity.saveAvatarButton().click();
    await identity.expectDialogHidden();

    const removed = await getAgent(org, seeded.agent.id);
    expect(removed.avatar_version ?? null).toBeNull();
    expect(removed.avatar_border_color).toBe("amber");
    await identity.expectHeaderInitials(seeded.agentName);

    await identity.openAvatarEditor(seeded.agentName);
    await expect(identity.dropzone()).toBeVisible({ timeout: 15_000 });
    await expect(identity.colorRadio("amber")).toHaveAttribute("aria-checked", "true");
    await identity.colorRadio("blue").click();
    await identity.saveAvatarButton().click();
    await identity.expectDialogHidden();

    const restored = await getAgent(org, seeded.agent.id);
    expect(restored.avatar_version ?? null).toBeNull();
    expect(restored.avatar_border_color).toBe("blue");
    await identity.expectHeaderInitials(seeded.agentName);
});
