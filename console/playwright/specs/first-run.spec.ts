import { mkdirSync } from "node:fs";
import { join } from "node:path";
import type { Page } from "@playwright/test";
import { expect, test } from "../fixtures";
import { t } from "../fixtures/i18n";

const THEMES = ["dark", "light"] as const;
const VIEWPORTS = [
    { width: 1440, height: 900 },
    { width: 768, height: 1024 },
    { width: 390, height: 844 },
];

type ActiveElement = { id: string; label: string };

async function activeElement(page: Page): Promise<ActiveElement> {
    return page.evaluate(() => {
        const element = document.activeElement as HTMLElement | null;
        return {
            id: element?.id ?? "",
            label: element?.getAttribute("aria-label") ?? element?.textContent?.trim() ?? "",
        };
    });
}

async function tabTo(
    page: Page,
    match: (element: ActiveElement) => boolean,
    maxTabs = 160,
): Promise<void> {
    await page.evaluate(() => {
        const element = document.activeElement;
        if (element instanceof HTMLElement) element.blur();
    });
    for (let index = 0; index < maxTabs; index += 1) {
        await page.keyboard.press("Tab");
        if (match(await activeElement(page))) return;
    }
    throw new Error(`tab target not reached after ${maxTabs} tabs`);
}

async function expectFocusVisible(page: Page): Promise<void> {
    await expect
        .poll(() =>
            page.evaluate(() => {
                const element = document.activeElement;
                if (!(element instanceof HTMLElement)) return false;
                const style = getComputedStyle(element);
                return style.boxShadow !== "none" || style.outlineStyle !== "none";
            }),
        )
        .toBe(true);
}

async function expectNoHorizontalOverflow(page: Page): Promise<void> {
    const overflow = await page.evaluate(
        () => document.documentElement.scrollWidth - window.innerWidth,
    );
    expect(overflow).toBeLessThanOrEqual(1);
}

async function captureMatrix(
    page: Page,
    directory: string,
    name: string,
    ready: () => Promise<void>,
): Promise<void> {
    for (const theme of THEMES) {
        for (const viewport of VIEWPORTS) {
            await page.setViewportSize(viewport);
            await page.evaluate((value: string) => {
                window.localStorage.setItem("poph-console.theme", value);
            }, theme);
            await page.reload();
            await ready();
            await expectNoHorizontalOverflow(page);
            await page.screenshot({
                path: join(directory, `${name}-${theme}-${viewport.width}.png`),
            });
        }
    }
    await page.setViewportSize({ width: 1440, height: 900 });
    await page.evaluate(() => {
        window.localStorage.setItem("poph-console.theme", "dark");
    });
    await page.reload();
    await ready();
}

test("[LHN-15] login, Connect a model, example company and first answer @first-run", async ({
    page,
    isolatedHarness,
}, testInfo) => {
    test.setTimeout(300_000);
    const harness = await isolatedHarness({ firstRun: true });
    const shots = process.env.LHN15_SCREENSHOTS_DIR ?? join(testInfo.outputDir, "screenshots");
    mkdirSync(shots, { recursive: true });

    const loginReady = async () => {
        await expect(page.getByRole("heading", { name: t("login.tokenScreenTitle") })).toBeVisible({
            timeout: 30_000,
        });
    };
    await page.goto(`${harness.baseUrl}/login/token`);
    await loginReady();
    await expect(page.getByText(t("login.tokenInstallHint"))).toBeVisible();
    await captureMatrix(page, shots, "login", loginReady);

    await page.getByLabel(t("login.tokenInstallLabel")).fill(harness.globalToken);
    await page.getByRole("button", { name: t("login.tokenSubmit") }).click();
    await expect.poll(() => new URL(page.url()).pathname, { timeout: 30_000 }).toBe("/orgs");

    const connectReady = async () => {
        await expect(page.getByRole("heading", { name: t("setup.connectTitle") })).toBeVisible({
            timeout: 30_000,
        });
    };
    await connectReady();
    await expect(
        page.getByText(t("setup.connectSubtitle")),
    ).toBeVisible();
    await captureMatrix(page, shots, "connect-model", connectReady);

    await tabTo(page, (element) => element.id === "poph-setup-address");
    await expectFocusVisible(page);
    await page.keyboard.type(harness.llm.url);
    await page.keyboard.press("Tab");
    expect((await activeElement(page)).id).toBe("poph-setup-model");
    await page.keyboard.type(harness.llm.model);
    await page.keyboard.press("Tab");
    expect((await activeElement(page)).id).toBe("poph-setup-key");
    await page.keyboard.type(harness.llm.key);
    await page.keyboard.press("Tab");
    expect((await activeElement(page)).label).toBe(t("setup.showKey"));
    await page.keyboard.press("Tab");
    expect((await activeElement(page)).label).toBe(t("setup.testAction"));
    await expectFocusVisible(page);
    await page.keyboard.press("Enter");
    await expect(
        page.getByRole("status").filter({ hasText: t("setup.testOkTool") }),
    ).toBeVisible({ timeout: 30_000 });

    await page.keyboard.press("Tab");
    expect((await activeElement(page)).label).toBe(t("setup.saveAction"));
    await page.keyboard.press("Enter");
    await expect(
        page.getByRole("status").filter({ hasText: t("setup.applying") }),
    ).toBeVisible({ timeout: 15_000 });
    await expect(
        page.getByRole("heading", { name: t("setup.firstRunTitle") }),
    ).toBeVisible({ timeout: 60_000 });

    const choicesReady = async () => {
        await expect(
            page.getByRole("heading", { name: t("setup.firstRunTitle") }),
        ).toBeVisible({ timeout: 30_000 });
    };
    await choicesReady();
    await captureMatrix(page, shots, "choices", choicesReady);

    await tabTo(page, (element) => element.label === t("setup.scratchAction"));
    await page.keyboard.press("Enter");
    const dialog = page.getByRole("dialog", { name: t("companies.newTitle") });
    await expect(dialog).toBeVisible({ timeout: 15_000 });
    await page.keyboard.press("Escape");
    await expect(dialog).toBeHidden({ timeout: 15_000 });
    await expect.poll(async () => (await activeElement(page)).label).toBe(t("setup.scratchAction"));

    await page.evaluate(() => {
        const element = document.activeElement;
        if (element instanceof HTMLElement) element.blur();
    });
    await tabTo(page, (element) => element.label === t("setup.exampleAction"));
    await page.keyboard.press("Enter");
    await expect
        .poll(() => new URL(page.url()).pathname, { timeout: 60_000 })
        .toMatch(/^\/orgs\/[^/]+\/agents\/[^/]+\/test-chat$/);

    const questions = page.locator(".poph-setup-suggested__item");
    const questionsReady = async () => {
        await expect(
            page.getByRole("heading", { name: t("setup.suggestedTitle") }),
        ).toBeVisible({ timeout: 30_000 });
        await expect(questions).toHaveCount(3, { timeout: 30_000 });
        await expect(questions.first()).toBeEnabled({ timeout: 30_000 });
    };
    await questionsReady();
    await expect(page.getByText(t("setup.indexPendingTitle"))).toBeVisible();
    const labels = await questions.allTextContents();
    expect(labels[0]).toContain("frame warranty");
    expect(labels[1]).toContain("Trail Helmet");
    expect(labels[2]).toContain("human agent");

    await captureMatrix(page, shots, "test-tab-questions", questionsReady);

    const firstQuestion = labels[0]!.trim();
    await page.getByRole("button", { name: firstQuestion }).focus();
    await page.keyboard.press("Enter");
    const reply = `Stub reply: ${firstQuestion}`;
    const messageLog = page.getByRole("log");
    await expect(messageLog.getByText(reply, { exact: true })).toBeVisible({ timeout: 60_000 });
    const whyButton = page.getByRole("button", { name: t("agentTestTab.why") });
    await expect(whyButton).toBeVisible({ timeout: 30_000 });

    const answerReady = async () => {
        await expect(messageLog.getByText(reply, { exact: true })).toBeVisible({ timeout: 30_000 });
        await expect(whyButton).toBeVisible({ timeout: 30_000 });
    };
    await captureMatrix(page, shots, "first-answer", answerReady);

    await whyButton.click();
    await expect(
        page.getByRole("heading", { name: t("agentTestTab.whyTitle") }),
    ).toBeVisible({ timeout: 30_000 });
});
