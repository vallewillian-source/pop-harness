import { describe, expect, it } from "vitest";
import {
    MCP_CLIENTS,
    MCP_DOCS_DEFAULT_URL,
    MCP_TOKEN_PLACEHOLDER,
    mcpBaseUrl,
    mcpDocsUrl,
    mcpSetupText,
    mcpSnippets,
    mcpTokenValue,
} from "./mcp/mcpSnippets";

const URL = "https://harness.example.test/mcp";
const SECRET = "poph_tok_1_abc123";

describe("MCP client snippets", () => {
    it("uses the POPH_MCP_TOKEN placeholder on every client by default", () => {
        for (const client of MCP_CLIENTS) {
            for (const snippet of mcpSnippets(client, URL)) {
                expect(snippet.content, `${client}/${snippet.id}`).not.toContain(SECRET);
                if (client !== "codex") {
                    expect(snippet.content, `${client}/${snippet.id}`).toContain(
                        MCP_TOKEN_PLACEHOLDER,
                    );
                }
            }
        }
    });

    it("renders the Claude Code command and .mcp.json with the endpoint", () => {
        const snippets = mcpSnippets("claude-code", URL);
        expect(snippets).toHaveLength(2);
        expect(snippets[0]?.content).toBe(
            `claude mcp add --transport http pop-harness ${URL} --header "Authorization: Bearer ${MCP_TOKEN_PLACEHOLDER}"`,
        );
        const file = JSON.parse(snippets[1]?.content ?? "{}") as Record<string, unknown>;
        expect(file).toEqual({
            mcpServers: {
                "pop-harness": {
                    type: "http",
                    url: URL,
                    headers: { Authorization: `Bearer ${MCP_TOKEN_PLACEHOLDER}` },
                },
            },
        });
    });

    it("renders the Codex config.toml with the bearer env variable", () => {
        const snippets = mcpSnippets("codex", URL);
        expect(snippets).toHaveLength(1);
        expect(snippets[0]?.labelKey).toBe("company.mcpSnippetCodexLabel");
        expect(snippets[0]?.content).toContain("[mcp_servers.pop-harness]");
        expect(snippets[0]?.content).toContain(`url = "${URL}"`);
        expect(snippets[0]?.content).toContain('bearer_token_env_var = "POPH_MCP_TOKEN"');
    });

    it("renders Cursor and VS Code mcp.json variants", () => {
        const snippets = mcpSnippets("cursor", URL);
        expect(snippets.map((snippet) => snippet.id)).toEqual(["cursor-json", "vscode-json"]);
        const cursor = JSON.parse(snippets[0]?.content ?? "{}") as Record<string, unknown>;
        expect(cursor).toEqual({
            mcpServers: {
                "pop-harness": {
                    url: URL,
                    headers: { Authorization: `Bearer ${MCP_TOKEN_PLACEHOLDER}` },
                },
            },
        });
        const vscode = JSON.parse(snippets[1]?.content ?? "{}") as Record<string, unknown>;
        expect(vscode).toEqual({
            servers: {
                "pop-harness": {
                    type: "http",
                    url: URL,
                    headers: { Authorization: `Bearer ${MCP_TOKEN_PLACEHOLDER}` },
                },
            },
        });
    });

    it("renders the Claude Desktop stdio bridge without the /mcp suffix", () => {
        const snippets = mcpSnippets("claude-desktop", URL);
        expect(snippets).toHaveLength(1);
        const config = JSON.parse(snippets[0]?.content ?? "{}") as {
            mcpServers: Record<string, { command: string; args: string[]; env: Record<string, string> }>;
        };
        expect(config.mcpServers["pop-harness"]).toEqual({
            command: "poph",
            args: ["mcp", "stdio", "--url", "https://harness.example.test"],
            env: { POPH_MCP_TOKEN: MCP_TOKEN_PLACEHOLDER },
        });
    });

    it("renders a curl call with Authorization and the JSON-RPC body", () => {
        const snippets = mcpSnippets("curl", URL);
        expect(snippets).toHaveLength(1);
        expect(snippets[0]?.content).toContain(`curl -sS "${URL}"`);
        expect(snippets[0]?.content).toContain(
            `-H "Authorization: Bearer ${MCP_TOKEN_PLACEHOLDER}"`,
        );
        expect(snippets[0]?.content).toContain('"method":"tools/list"');
    });

    it("substitutes a real token only when one is passed, joining every snippet for setup copy", () => {
        expect(mcpTokenValue("")).toBe(MCP_TOKEN_PLACEHOLDER);
        const text = mcpSetupText("claude-code", URL, SECRET);
        expect(text).toContain(`Bearer ${SECRET}`);
        expect(text).not.toContain(MCP_TOKEN_PLACEHOLDER);
        expect(mcpSnippets("codex", URL, SECRET)[0]?.content).not.toContain(SECRET);
    });
});

describe("MCP helper URLs", () => {
    it("removes a trailing /mcp and trailing slashes from the base URL", () => {
        expect(mcpBaseUrl("https://host/mcp")).toBe("https://host");
        expect(mcpBaseUrl("https://host/mcp/")).toBe("https://host");
        expect(mcpBaseUrl("https://host/prefix/mcp")).toBe("https://host/prefix");
        expect(mcpBaseUrl("https://host")).toBe("https://host");
    });

    it("uses the configured help base for the guide link and falls back to GitHub", () => {
        expect(mcpDocsUrl("")).toBe(MCP_DOCS_DEFAULT_URL);
        expect(mcpDocsUrl("https://docs.example.test/")).toBe(
            "https://docs.example.test/docs/guides/mcp.md",
        );
    });
});
