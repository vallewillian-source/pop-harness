import type { TranslationKey } from "../../../i18n/catalog";
import type { TranslationParams } from "../../../i18n/types";

export const MCP_CLIENTS = [
    "claude-code",
    "codex",
    "cursor",
    "claude-desktop",
    "curl",
] as const;

export type McpClient = (typeof MCP_CLIENTS)[number];

export const MCP_CLIENT_LABEL: Record<McpClient, TranslationKey> = {
    "claude-code": "company.mcpClientClaudeCode",
    codex: "company.mcpClientCodex",
    cursor: "company.mcpClientCursor",
    "claude-desktop": "company.mcpClientDesktop",
    curl: "company.mcpClientCurl",
};

export const MCP_TOKEN_PLACEHOLDER = "${POPH_MCP_TOKEN}";

export const MCP_DOCS_DEFAULT_URL =
    "https://github.com/vallewillian-source/pop-harness/blob/main/docs/guides/mcp.md";

export type McpSnippet = {
    id: string;
    labelKey: TranslationKey;
    content: string;
};

export type McpCopyHandler = (
    text: string,
    noticeKey: TranslationKey,
    params?: TranslationParams,
) => void;

export function mcpTokenValue(token?: string): string {
    const clean = (token ?? "").trim();
    return clean === "" ? MCP_TOKEN_PLACEHOLDER : clean;
}

export function mcpBaseUrl(endpointUrl: string): string {
    const clean = endpointUrl.trim().replace(/\/+$/, "");
    if (clean.endsWith("/mcp")) return clean.slice(0, -4);
    return clean;
}

export function mcpDocsUrl(helpUrl: string): string {
    const base = helpUrl.trim().replace(/\/+$/, "");
    if (base === "") return MCP_DOCS_DEFAULT_URL;
    return `${base}/docs/guides/mcp.md`;
}

function claudeCodeSnippets(endpointUrl: string, token: string): McpSnippet[] {
    const command = `claude mcp add --transport http pop-harness ${endpointUrl} --header "Authorization: Bearer ${token}"`;
    const file = JSON.stringify(
        {
            mcpServers: {
                "pop-harness": {
                    type: "http",
                    url: endpointUrl,
                    headers: {
                        Authorization: `Bearer ${token}`,
                    },
                },
            },
        },
        null,
        2,
    );
    return [
        { id: "claude-code-cli", labelKey: "company.mcpSnippetCliLabel", content: command },
        { id: "claude-code-file", labelKey: "company.mcpSnippetClaudeFileLabel", content: file },
    ];
}

function codexSnippets(endpointUrl: string): McpSnippet[] {
    const config = [
        "[mcp_servers.pop-harness]",
        `url = ${JSON.stringify(endpointUrl)}`,
        'bearer_token_env_var = "POPH_MCP_TOKEN"',
    ].join("\n");
    return [{ id: "codex-config", labelKey: "company.mcpSnippetCodexLabel", content: config }];
}

function cursorSnippets(endpointUrl: string, token: string): McpSnippet[] {
    const cursor = JSON.stringify(
        {
            mcpServers: {
                "pop-harness": {
                    url: endpointUrl,
                    headers: {
                        Authorization: `Bearer ${token}`,
                    },
                },
            },
        },
        null,
        2,
    );
    const vscode = JSON.stringify(
        {
            servers: {
                "pop-harness": {
                    type: "http",
                    url: endpointUrl,
                    headers: {
                        Authorization: `Bearer ${token}`,
                    },
                },
            },
        },
        null,
        2,
    );
    return [
        { id: "cursor-json", labelKey: "company.mcpSnippetCursorLabel", content: cursor },
        { id: "vscode-json", labelKey: "company.mcpSnippetVsCodeLabel", content: vscode },
    ];
}

function claudeDesktopSnippets(endpointUrl: string, token: string): McpSnippet[] {
    const config = JSON.stringify(
        {
            mcpServers: {
                "pop-harness": {
                    command: "poph",
                    args: ["mcp", "stdio", "--url", mcpBaseUrl(endpointUrl)],
                    env: {
                        POPH_MCP_TOKEN: token,
                    },
                },
            },
        },
        null,
        2,
    );
    return [
        {
            id: "claude-desktop-config",
            labelKey: "company.mcpSnippetDesktopLabel",
            content: config,
        },
    ];
}

function curlSnippets(endpointUrl: string, token: string): McpSnippet[] {
    const body = '{"jsonrpc":"2.0","id":1,"method":"tools/list","params":{}}';
    const command = [
        `curl -sS "${endpointUrl}" \\`,
        `  -H "Authorization: Bearer ${token}" \\`,
        '  -H "Content-Type: application/json" \\',
        '  -H "Accept: application/json, text/event-stream" \\',
        `  -d '${body}'`,
    ].join("\n");
    return [{ id: "curl", labelKey: "company.mcpSnippetCurlLabel", content: command }];
}

export function mcpSnippets(
    client: McpClient,
    endpointUrl: string,
    token?: string,
): McpSnippet[] {
    const url = endpointUrl.trim();
    const value = mcpTokenValue(token);
    switch (client) {
        case "claude-code":
            return claudeCodeSnippets(url, value);
        case "codex":
            return codexSnippets(url);
        case "cursor":
            return cursorSnippets(url, value);
        case "claude-desktop":
            return claudeDesktopSnippets(url, value);
        case "curl":
            return curlSnippets(url, value);
    }
}

export function mcpSetupText(
    client: McpClient,
    endpointUrl: string,
    token?: string,
): string {
    return mcpSnippets(client, endpointUrl, token)
        .map((snippet) => snippet.content)
        .join("\n\n");
}
