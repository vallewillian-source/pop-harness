import { expect, test } from "@playwright/test";
import config from "../playwright.config";

function projectNamed(name: string) {
    const project = config.projects?.find((candidate) => candidate.name === name);
    expect(project, `missing project ${name}`).toBeDefined();
    return project;
}

test("contract names the four projects", () => {
    expect(config.projects?.map((project) => project.name)).toEqual([
        "desktop-light",
        "desktop-dark",
        "mobile-light",
        "mobile-dark",
    ]);
});

test("contract matrix projects grep matrix tests", () => {
    for (const name of ["desktop-dark", "mobile-light", "mobile-dark"]) {
        const project = projectNamed(name);
        expect(String(project?.grep), name).toBe("/@matrix/");
    }
});

test("contract desktop-light runs every test at desktop size", () => {
    const project = projectNamed("desktop-light");
    expect(project?.grep).toBeUndefined();
    expect(project?.grepInvert).toBeUndefined();
    expect(project?.use?.viewport).toEqual({ width: 1440, height: 900 });
    expect(projectNamed("desktop-dark")?.use?.viewport).toEqual({ width: 1440, height: 900 });
});

test("contract mobile projects use mobile size", () => {
    expect(projectNamed("mobile-light")?.use?.viewport).toEqual({ width: 390, height: 844 });
    expect(projectNamed("mobile-dark")?.use?.viewport).toEqual({ width: 390, height: 844 });
});

test("contract runner defaults stay manual and failure-only", () => {
    expect(config.retries).toBe(0);
    expect(config.fullyParallel).toBe(false);
    expect(String(config.testDir)).toContain("specs");
    expect(String(config.testMatch)).toContain("*.spec.ts");
    expect(config.use?.trace).toBe("retain-on-failure");
    expect(config.use?.video).toBe("retain-on-failure");
    expect(config.use?.locale).toBe("en-US");
    if (process.env.POPH_E2E_BROWSER === "bundled") {
        expect(config.use?.channel).toBeUndefined();
    } else {
        expect(config.use?.channel).toBe("chrome");
    }
});
