import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { test, expect } from "../harness/test";
import {
    fillExact,
    findPage,
    isConnectPage,
    isRemoteUrl,
    launchDesktopApp,
    recordProfile,
    userDataDir,
    waitForConnectPage,
    windowUrls,
} from "../harness/desktop";

test("DSK-02 invalid input and a non-Harness server are refused", async ({}, testInfo) => {
    await recordProfile(testInfo, "prompt");
    const app = await launchDesktopApp("prompt", userDataDir("dsk-02"));
    const connect = await waitForConnectPage(app);
    const input = connect.getByLabel("Server address");
    await fillExact(input, "ftp://example.com");
    await expect(connect.getByText("Only http and https addresses are supported.")).toBeVisible();
    await expect(input).toHaveAttribute("aria-invalid", "true");
    await connect.getByRole("button", { name: "Connect" }).click();
    await expect(connect.getByText("Only http and https addresses are supported.")).toBeVisible();
    expect(findPage(app, (url) => isRemoteUrl(url))).toBeUndefined();
    expect(windowUrls(app).every(isConnectPage)).toBe(true);
    await fillExact(input, "http://example.com/path");
    await expect(connect.getByText("Enter only the server address, without a path.")).toBeVisible();
    await connect.getByRole("button", { name: "Connect" }).click();
    await expect(connect.getByText("Enter only the server address, without a path.")).toBeVisible();
    await expect(connect.getByLabel("Server address")).toBeEnabled();
    expect(windowUrls(app).every(isConnectPage)).toBe(true);
    const notHarness = createServer((_request, response) => {
        response.statusCode = 200;
        response.setHeader("content-type", "text/plain");
        response.end("not a harness server");
    });
    await new Promise<void>((resolvePromise) => {
        notHarness.listen(0, "127.0.0.1", resolvePromise);
    });
    try {
        const port = (notHarness.address() as AddressInfo).port;
        const address = `127.0.0.1:${port}`;
        await fillExact(input, address);
        await expect(connect.getByText(`http://${address}`, { exact: true })).toBeVisible();
        await connect.getByRole("button", { name: "Connect" }).click();
        await expect(
            connect.getByRole("alert").filter({ hasText: "This address is not a POP Harness server." }),
        ).toBeVisible({ timeout: 15_000 });
        await expect(input).toBeEnabled({ timeout: 10_000 });
        await expect(connect.getByRole("button", { name: "Connect" })).toBeEnabled();
        await expect(connect.getByRole("button", { name: "Connect" })).toHaveText("Connect");
        expect(findPage(app, (url) => isRemoteUrl(url, `http://${address}`))).toBeUndefined();
        expect(windowUrls(app).every(isConnectPage)).toBe(true);
    } finally {
        await new Promise<void>((resolvePromise) => {
            notHarness.close(() => resolvePromise());
        });
    }
});
