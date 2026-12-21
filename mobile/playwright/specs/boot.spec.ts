import { expect, test } from "../fixtures/app";

interface UiConfigShape {
    product_name?: unknown;
    pop_auth?: unknown;
}

test("[AUTH-01] boots with the brand from ui-config @smoke", async ({
    page,
    harness,
    mobileBaseUrl,
    openMobile,
    installAuth,
}) => {
    const auth = await installAuth(page.context(), {
        sub: "usr_e2e_mobile_boot",
        name: "E2E Mobile Boot",
        email: "boot@e2e.invalid",
        password: "e2e-mobile-password",
        organizations: [
            { org_id: "org-e2e-mobile-boot", name: "E2E Mobile Boot Org", roles: ["owner"] },
        ],
    });
    expect(auth.activeOrgId()).toBe("org-e2e-mobile-boot");
    auth.expire();

    const pageErrors: string[] = [];
    page.on("pageerror", (error) => {
        pageErrors.push(error.message);
    });

    const direct = await fetch(`${harness.baseUrl}/admin/v1/ui-config`, {
        signal: AbortSignal.timeout(30_000),
    });
    expect(direct.status).toBe(200);
    const directConfig = (await direct.json()) as UiConfigShape;

    const proxied = await fetch(`${mobileBaseUrl}/admin/v1/ui-config`, {
        signal: AbortSignal.timeout(30_000),
    });
    expect(proxied.status).toBe(200);
    const proxiedConfig = (await proxied.json()) as UiConfigShape;
    expect(proxiedConfig.product_name).toBe(directConfig.product_name);
    expect(typeof proxiedConfig.product_name).toBe("string");
    expect(proxiedConfig.product_name).not.toBe("");
    expect(proxiedConfig.pop_auth).toBe(true);

    await openMobile("/");
    await expect
        .poll(() => page.url(), { timeout: 30_000 })
        .toContain("/login");
    expect(pageErrors).toEqual([]);
});
