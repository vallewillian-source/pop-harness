import { expect, test } from "../fixtures";
import { t } from "../fixtures/i18n";
import { DiagnosticsPage } from "../pages/diagnostics";
import { ShellPage } from "../pages/shell";

test("[DIAG-01] admin sees diagnostics only in advanced mode on both diagnostico and operacao routes", async ({
    harness,
    org,
    loginAs,
    prefs,
}) => {
    const context = await loginAs("admin", { name: "Diag Admin" });
    const page = await context.newPage();
    try {
        await prefs(context, { mode: "essential", theme: "light", locale: "en-US" });
        const shell = new ShellPage(page, harness.baseUrl);
        const diagnostics = new DiagnosticsPage(page, harness.baseUrl);
        await shell.gotoOrg(org.id, "inicio");
        await expect(shell.accountButtonFor("Diag Admin")).toBeVisible({ timeout: 30_000 });
        await expect
            .poll(async () => shell.navLink("shell.navDiagnostics").count(), { timeout: 15_000 })
            .toBe(0);

        await shell.accountButtonFor("Diag Admin").click();
        await expect(shell.accountMenu()).toBeVisible({ timeout: 15_000 });
        await shell.menuItem(t("shell.accountModeOff")).click();
        await expect
            .poll(() => page.evaluate(() => window.localStorage.getItem("poph-console.mode")), {
                timeout: 15_000,
            })
            .toBe("advanced");

        const link = page.getByRole("link", { name: t("shell.navDiagnostics"), exact: true });
        await expect(link).toBeVisible({ timeout: 15_000 });
        await link.click();
        await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/diagnostico");
        await diagnostics.expectLoaded();
        await expect(diagnostics.serviceCheck()).toBeVisible({ timeout: 30_000 });
        await expect(diagnostics.pluginsHint()).toBeVisible({ timeout: 30_000 });
        await expect(diagnostics.commandsHeading()).toBeVisible({ timeout: 30_000 });

        await diagnostics.gotoRoute(org.id, "operacao");
        await expect.poll(() => page.url(), { timeout: 15_000 }).toContain("/operacao");
        await diagnostics.expectLoaded();
        await expect(diagnostics.serviceCheck()).toBeVisible({ timeout: 30_000 });
    } finally {
        await context.close().catch(() => undefined);
    }
});

test("[DIAG-01] operator in advanced mode has no diagnostics nav and both routes redirect to home", async ({
    harness,
    org,
    loginAs,
    prefs,
}) => {
    const context = await loginAs("operator", { name: "Diag Operator" });
    const page = await context.newPage();
    try {
        await prefs(context, { mode: "advanced", theme: "light", locale: "en-US" });
        const shell = new ShellPage(page, harness.baseUrl);
        const diagnostics = new DiagnosticsPage(page, harness.baseUrl);
        await shell.gotoOrg(org.id, "inicio");
        await expect(shell.accountButtonFor("Diag Operator")).toBeVisible({ timeout: 30_000 });
        await expect
            .poll(async () => shell.navLink("shell.navDiagnostics").count(), { timeout: 15_000 })
            .toBe(0);

        await diagnostics.gotoRoute(org.id, "diagnostico");
        await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inicio`);
        await expect(diagnostics.heading()).toHaveCount(0);

        await diagnostics.gotoRoute(org.id, "operacao");
        await expect.poll(() => page.url(), { timeout: 30_000 }).toContain(`/orgs/${org.id}/inicio`);
        await expect(diagnostics.heading()).toHaveCount(0);
    } finally {
        await context.close().catch(() => undefined);
    }
});
