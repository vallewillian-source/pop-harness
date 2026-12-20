import type { Page, TestInfo } from "@playwright/test";
import { expect, test, uniquePart } from "../fixtures";
import { McpPage } from "../pages/mcp";

interface PageErrors {
    consoleErrors: string[];
    pageErrors: string[];
}

function watchErrors(page: Page): PageErrors {
    const errors: PageErrors = { consoleErrors: [], pageErrors: [] };
    page.on("console", (message) => {
        if (message.type() !== "error") {
            return;
        }
        const text = message.text();
        const url = message.location().url;
        if (url.includes("/manifests/") && text.includes("status of 404")) {
            return;
        }
        errors.consoleErrors.push(`${text} @ ${url}`);
    });
    page.on("pageerror", (error) => {
        errors.pageErrors.push(error.message);
    });
    return errors;
}

function expectedTheme(projectName: string): "dark" | "light" {
    return projectName.includes("dark") ? "dark" : "light";
}

async function expectClean(page: Page, errors: PageErrors, testInfo: TestInfo): Promise<void> {
    await expect
        .poll(() => page.evaluate(() => document.documentElement.getAttribute("data-theme")), {
            timeout: 15_000,
        })
        .toBe(expectedTheme(testInfo.project.name));
    await expect
        .poll(() => page.evaluate(() => document.documentElement.scrollWidth <= window.innerWidth), {
            timeout: 15_000,
            message: "horizontal overflow on mcp tab",
        })
        .toBe(true);
    expect(errors.pageErrors, "pageerror on mcp tab").toEqual([]);
    expect(errors.consoleErrors, "console.error on mcp tab").toEqual([]);
    const body = await page.screenshot();
    await testInfo.attach(`${testInfo.project.name}/mcp.png`, {
        body,
        contentType: "image/png",
    });
}

interface RpcReply {
    status: number;
    body: Record<string, unknown>;
}

async function rpc(
    endpoint: string,
    token: string,
    method: string,
    params: Record<string, unknown>,
    extraHeaders: Record<string, string> = {},
): Promise<RpcReply> {
    const meta = {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientInfo": { name: "e2e-mcp", version: "1" },
        "io.modelcontextprotocol/clientCapabilities": {},
    };
    const response = await fetch(endpoint, {
        method: "POST",
        headers: {
            authorization: `Bearer ${token}`,
            "content-type": "application/json",
            accept: "application/json, text/event-stream",
            "mcp-protocol-version": "2026-07-28",
            "mcp-method": method,
            ...extraHeaders,
        },
        body: JSON.stringify({
            jsonrpc: "2.0",
            id: 1,
            method,
            params: { _meta: meta, ...params },
        }),
        signal: AbortSignal.timeout(30_000),
    });
    const text = await response.text();
    const dataLine = text
        .split("\n")
        .filter((line) => line.startsWith("data:"))
        .pop();
    const parsed = JSON.parse(dataLine ? dataLine.slice(5).trim() : text) as Record<
        string,
        unknown
    >;
    return { status: response.status, body: parsed };
}

function recordOf(value: unknown): Record<string, unknown> {
    return typeof value === "object" && value !== null
        ? (value as Record<string, unknown>)
        : {};
}

test("[MCP-01] admin enables MCP, creates a read key and calls it over JSON-RPC @mcp @matrix", async (
    { page, harness, org, tokenLogin, prefs, loginAs },
    testInfo,
) => {
    await prefs(page.context(), {
        rail: "expanded",
        mode: "advanced",
        theme: expectedTheme(testInfo.project.name),
        locale: "en-US",
    });
    await tokenLogin(page, org.token);
    const errors = watchErrors(page);
    const mcp = new McpPage(page, harness.baseUrl);
    await mcp.gotoMcp(org.id);
    await mcp.expectLoaded();
    await mcp.enableAndSave();

    const label = `e2e-mcp-${uniquePart()}`;
    const secret = await mcp.createReadKey(label);
    await expect(page.getByText(label).first()).toBeVisible({ timeout: 15_000 });

    const settings = await org.api.request<{ endpoint_url: string }>(
        "GET",
        `/admin/v1/orgs/${org.id}/mcp`,
        org.token,
    );
    expect(settings.endpoint_url).toContain("/mcp");

    const discover = await rpc(settings.endpoint_url, secret, "server/discover", {
        _meta: {
            "io.modelcontextprotocol/protocolVersion": "2026-07-28",
            "io.modelcontextprotocol/clientInfo": { name: "e2e-mcp", version: "1" },
            "io.modelcontextprotocol/clientCapabilities": {},
        },
    });
    expect(discover.status).toBe(200);
    const discoverResult = recordOf(discover.body.result);
    expect(discoverResult.supportedVersions).toEqual(["2026-07-28", "2025-11-25"]);

    const listed = await rpc(settings.endpoint_url, secret, "tools/list", {});
    expect(listed.status).toBe(200);
    const tools = recordOf(listed.body.result).tools as Array<Record<string, unknown>>;
    const names = tools.map((tool) => tool.name);
    expect(names).toContain("instance_status");
    expect(names).toContain("org_get");
    expect(names).not.toContain("org_update");

    const called = await rpc(
        settings.endpoint_url,
        secret,
        "tools/call",
        { name: "instance_status", arguments: {} },
        { "mcp-name": "instance_status" },
    );
    expect(called.status).toBe(200);
    expect(recordOf(called.body.result).isError).not.toBe(true);

    const denied = await rpc(
        settings.endpoint_url,
        secret,
        "tools/call",
        { name: "org_update", arguments: {} },
        { "mcp-name": "org_update" },
    );
    expect(denied.status).toBe(403);

    const mcpKeyOnRest = await fetch(`${harness.baseUrl}/admin/v1/orgs`, {
        headers: { authorization: `Bearer ${secret}` },
        signal: AbortSignal.timeout(30_000),
    });
    expect(mcpKeyOnRest.status).toBe(401);

    await mcp.activityRefreshButton().click();
    await expect(page.getByText("instance_status").first()).toBeVisible({ timeout: 30_000 });
    await expectClean(page, errors, testInfo);

    const operatorContext = await loginAs("operator");
    await prefs(operatorContext, {
        rail: "expanded",
        mode: "essential",
        theme: expectedTheme(testInfo.project.name),
        locale: "en-US",
    });
    const operatorPage = await operatorContext.newPage();
    await new McpPage(operatorPage, harness.baseUrl).gotoMcp(org.id);
    await expect
        .poll(() => operatorPage.url(), { timeout: 30_000 })
        .toContain(`/orgs/${org.id}/inicio`);
    await expect(new McpPage(operatorPage, harness.baseUrl).title()).toHaveCount(0);
});
