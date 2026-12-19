import { readFileSync } from "node:fs";
import { test, expect } from "../harness/test";
import {
    connectToServer,
    expectConsoleLogin,
    launchDesktopApp,
    recordProfile,
    userDataDir,
} from "../harness/desktop";

test("DSK-10 renderers run sandboxed", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-10"));
    const { remote } = await connectToServer(app);
    await expectConsoleLogin(remote);
    const hostProbe = await app.evaluate(({ app: electronApp, webContents }) => ({
        noSandboxSwitch: electronApp.commandLine.hasSwitch("no-sandbox"),
        argv: process.argv,
        metrics: electronApp.getAppMetrics().map((metric) => ({
            type: metric.type,
            pid: metric.pid,
            sandboxed: typeof metric.sandboxed === "boolean" ? metric.sandboxed : null,
        })),
        renderers: webContents.getAllWebContents().map((contents) => ({
            type: contents.getType(),
            url: contents.getURL(),
            pid: contents.getOSProcessId(),
        })),
    }));
    expect(hostProbe.noSandboxSwitch).toBe(false);
    expect(hostProbe.argv).not.toContain("--no-sandbox");
    expect(hostProbe.renderers.length).toBeGreaterThanOrEqual(2);
    expect(hostProbe.metrics.some((metric) => metric.type === "Tab")).toBe(true);
    const probe = {
        platform: process.platform,
        noSandboxSwitch: hostProbe.noSandboxSwitch,
        argv: hostProbe.argv,
        metrics: hostProbe.metrics,
        renderers: [] as Array<{
            url: string;
            pid: number;
            noNewPrivs: string;
            seccomp: string;
            nestedPid: boolean;
            enableSandboxFlag: boolean;
            noSandboxFlag: boolean;
            capabilities: string;
        }>,
    };
    for (const renderer of hostProbe.renderers) {
        if (process.platform === "linux") {
            const status = readFileSync(`/proc/${renderer.pid}/status`, "utf8");
            const field = (name: string): string => {
                const line = status.split("\n").find((entry) => entry.startsWith(`${name}:`));
                return line === undefined ? "" : line.slice(name.length + 1).trim();
            };
            const cmdline = readFileSync(`/proc/${renderer.pid}/cmdline`, "utf8");
            probe.renderers.push({
                url: renderer.url,
                pid: renderer.pid,
                noNewPrivs: field("NoNewPrivs"),
                seccomp: field("Seccomp"),
                nestedPid: field("NSpid").split(/\s+/).filter((part) => part.length > 0).length >= 2,
                enableSandboxFlag: cmdline.includes("--enable-sandbox"),
                noSandboxFlag: cmdline.includes("--no-sandbox"),
                capabilities: field("CapEff"),
            });
        } else {
            const metric = hostProbe.metrics.find((item) => item.pid === renderer.pid);
            expect(metric?.sandboxed).toBe(true);
        }
    }
    if (process.platform === "linux") {
        expect(probe.renderers.length).toBeGreaterThanOrEqual(2);
        for (const renderer of probe.renderers) {
            expect(renderer.noNewPrivs).toBe("1");
            expect(renderer.seccomp).toBe("2");
            expect(renderer.nestedPid).toBe(true);
            expect(renderer.enableSandboxFlag).toBe(true);
            expect(renderer.noSandboxFlag).toBe(false);
            expect(renderer.capabilities).toBe("0000000000000000");
        }
    }
    console.log(`DSK-10 sandbox probe: ${JSON.stringify(probe)}`);
});
