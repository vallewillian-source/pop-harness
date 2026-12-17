export type RawMessage = Record<string, unknown>;
export type RawTool = Record<string, unknown>;

export interface ChatRequest {
    messages: RawMessage[];
    tools: RawTool[];
}

export type Decision =
    | { kind: "fail"; status: number; message: string }
    | { kind: "text"; text: string; slow: boolean }
    | { kind: "tool"; name: string; arguments: Record<string, unknown> };

const MARKDOWN_TEXT = [
    "# Stub markdown",
    "",
    "This reply shows **bold** text.",
    "",
    "- first item",
    "- second item",
    "",
    "See [the stub docs](https://example.test/docs).",
    "",
    "| Name | Value |",
    "| --- | --- |",
    "| alpha | 1 |",
    "",
].join("\n");

const SLOW_TEXT = "Slow reply arriving in spaced chunks for streaming checks.";

function recordOf(value: unknown): Record<string, unknown> | null {
    return typeof value === "object" && value !== null
        ? (value as Record<string, unknown>)
        : null;
}

function stringOf(value: unknown): string {
    return typeof value === "string" ? value : "";
}

function messageText(message: RawMessage): string {
    const content = message.content;
    if (typeof content === "string") {
        return content;
    }
    if (!Array.isArray(content)) {
        return "";
    }
    let text = "";
    for (const part of content) {
        const record = recordOf(part);
        if (!record) {
            continue;
        }
        const direct = stringOf(record.text);
        text += direct !== "" ? direct : stringOf(record.content);
    }
    return text;
}

function lastUserText(messages: RawMessage[]): string {
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (message && stringOf(message.role) === "user") {
            return messageText(message);
        }
    }
    return "";
}

function lastToolText(messages: RawMessage[]): string | null {
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (message && stringOf(message.role) === "tool") {
            return messageText(message);
        }
    }
    return null;
}

function lastAssistantToolName(messages: RawMessage[]): string {
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (!message || stringOf(message.role) !== "assistant") {
            continue;
        }
        const calls = message.tool_calls;
        if (!Array.isArray(calls) || calls.length === 0) {
            continue;
        }
        const first = recordOf(calls[0]);
        const fn = recordOf(first?.function);
        const name = stringOf(fn?.name) || stringOf(first?.name);
        if (name !== "") {
            return name;
        }
    }
    return "";
}

function offeredToolNames(tools: RawTool[]): string[] {
    const names: string[] = [];
    for (const tool of tools) {
        const fn = recordOf(tool.function);
        const name = stringOf(fn?.name) || stringOf(tool.name);
        if (name !== "") {
            names.push(name);
        }
    }
    return names;
}

function markerArgument(text: string, marker: string): string {
    const match = new RegExp(`${marker}\\s+([^\\n]*)`).exec(text);
    return match?.[1]?.trim() ?? "";
}

function firstExcerpt(text: string): string {
    const line =
        text
            .split("\n")
            .map((part) => part.trim())
            .find((part) => part !== "") ?? "";
    return [...line].slice(0, 200).join("");
}

function portraitCommitId(messages: RawMessage[]): string {
    const joined = messages.map(messageText).join("\n");
    const match = /(?:^|\n)\s*[+~\-]?\s*c\s+(\S+)\s+commit\b/.exec(joined);
    return match?.[1] ?? "";
}

function finalText(toolName: string, toolText: string): string {
    const excerpt = firstExcerpt(toolText);
    if (toolName === "ui_read") {
        return excerpt === "" ? "# Screen read\n" : `# Screen read\n\n${excerpt}\n`;
    }
    if (toolName === "ui_act") {
        return excerpt === ""
            ? "Applied the requested action."
            : `Applied the requested action. ${excerpt}`;
    }
    return excerpt === ""
        ? "Based on the tool result."
        : `Based on the tool result: ${excerpt}`;
}

export function decide(request: ChatRequest): Decision {
    const toolText = lastToolText(request.messages);
    if (toolText !== null) {
        return {
            kind: "text",
            text: finalText(lastAssistantToolName(request.messages), toolText),
            slow: false,
        };
    }
    const userText = lastUserText(request.messages);
    if (userText.includes("E2E:FAIL")) {
        return { kind: "fail", status: 500, message: "stub failure requested by marker" };
    }
    const offered = offeredToolNames(request.tools);
    const assistant = offered.includes("ui_act") || offered.includes("ui_read");
    if (assistant) {
        const fill = /E2E:BOT_FILL\s+(\S+)\s+([^\n]*)/.exec(userText);
        if (fill) {
            const actions: Record<string, unknown>[] = [
                { type: "fill", id: fill[1] ?? "", value: (fill[2] ?? "").trim() },
            ];
            const commitId = portraitCommitId(request.messages);
            if (commitId !== "") {
                actions.push({ type: "click", id: commitId });
            }
            return { kind: "tool", name: "ui_act", arguments: { actions } };
        }
        if (userText.includes("E2E:BOT_READ")) {
            return { kind: "tool", name: "ui_read", arguments: { screen: true } };
        }
    }
    if (userText.includes("E2E:KB")) {
        const args: Record<string, unknown> = {};
        args["consulta"] = markerArgument(userText, "E2E:KB");
        return { kind: "tool", name: "consultar_base", arguments: args };
    }
    if (userText.includes("E2E:PRODUCT")) {
        const args: Record<string, unknown> = {};
        args["termo"] = markerArgument(userText, "E2E:PRODUCT");
        return { kind: "tool", name: "buscar_produto", arguments: args };
    }
    if (userText.includes("E2E:SEND_FILE")) {
        const fileId = markerArgument(userText, "E2E:SEND_FILE").split(/\s+/)[0] ?? "";
        return { kind: "tool", name: "enviar_arquivo", arguments: { id: fileId } };
    }
    if (userText.includes("E2E:TRANSFER")) {
        const reason = markerArgument(userText, "E2E:TRANSFER");
        const args: Record<string, unknown> = reason === "" ? {} : { reason };
        return { kind: "tool", name: "transferir", arguments: args };
    }
    if (userText.includes("E2E:MARKDOWN")) {
        return { kind: "text", text: MARKDOWN_TEXT, slow: false };
    }
    if (userText.includes("E2E:SLOW")) {
        return { kind: "text", text: SLOW_TEXT, slow: true };
    }
    const collapsed = [...userText.trim().replace(/\s+/g, " ")].slice(0, 500).join("");
    return {
        kind: "text",
        text: collapsed === "" ? "Stub reply." : `Stub reply: ${collapsed}`,
        slow: false,
    };
}
