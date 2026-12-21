import {
    expect,
    test as consoleTest,
    uniquePart,
    type E2eOrg,
    type E2eRole,
} from "../../../console/playwright/fixtures/index";
import { e2eOutDir, readRunJson, runJsonPath } from "../../../console/playwright/fixtures/bridge";
import {
    authUserForOrganizations,
    installAuthRoutes,
    twoOrganizationUser,
    type AuthRoutesHandle,
    type AuthStubOrganization,
    type AuthStubSeed,
} from "./auth-routes";

export { expect, uniquePart };
export type { E2eOrg, E2eRole };
export {
    authUserForOrganizations,
    installAuthRoutes,
    twoOrganizationUser,
} from "./auth-routes";
export type {
    AuthRoutesHandle,
    AuthStubOrganization,
    AuthStubSeed,
} from "./auth-routes";

interface MobileRunShape {
    mobileBaseUrl?: unknown;
    bridgeUrl?: unknown;
}

export function readMobileRun(): { mobileBaseUrl: string; bridgeUrl: string } {
    const run = readRunJson(e2eOutDir()) as unknown as MobileRunShape;
    if (typeof run.mobileBaseUrl !== "string" || run.mobileBaseUrl === "") {
        throw new Error(
            `mobile web server address is missing in ${runJsonPath(e2eOutDir())}; run with mobile/scripts/e2e.sh so global setup starts serve-web.mjs`,
        );
    }
    if (typeof run.bridgeUrl !== "string" || run.bridgeUrl === "") {
        throw new Error("e2e bridge address is missing from the run record");
    }
    return { mobileBaseUrl: run.mobileBaseUrl, bridgeUrl: run.bridgeUrl };
}

export interface MobileFixtures {
    mobileBaseUrl: string;
    installAuth(
        context: Parameters<typeof installAuthRoutes>[0],
        seed: AuthStubSeed,
    ): Promise<AuthRoutesHandle>;
    openMobile(path?: string): Promise<void>;
}

export const test = consoleTest.extend<MobileFixtures>({
    mobileBaseUrl: async ({}, use) => {
        await use(readMobileRun().mobileBaseUrl);
    },
    installAuth: async ({}, use) => {
        const { bridgeUrl } = readMobileRun();
        const installAuth: MobileFixtures["installAuth"] = async (context, seed) =>
            installAuthRoutes(context, seed, bridgeUrl);
        await use(installAuth);
    },
    openMobile: async ({ page, mobileBaseUrl }, use) => {
        const openMobile: MobileFixtures["openMobile"] = async (path = "/") => {
            const suffix = path.startsWith("/") ? path : `/${path}`;
            await page.goto(`${mobileBaseUrl}${suffix}`);
        };
        await use(openMobile);
    },
});
