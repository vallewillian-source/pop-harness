export type ChatDialect = "whatsapp" | "markdown";

const FENCE = /^(`{3,}|~{3,})/;
const SETEXT = /^\s*(=+|-+)\s*$/;
const LIST_ITEM = /^\s*(?:[-*+]|\d+[.)])\s+/;
const AUTOLINK = /^<[A-Za-z][A-Za-z0-9+.-]*:[^<>\s]*>$/;
const EMAIL_AUTOLINK = /^<[^<>\s]+@[^<>\s]+>$/;

function escapeHtmlTag(text: string): string {
    return text.replace(/<[^<>]*>/g, (tag) =>
        AUTOLINK.test(tag) || EMAIL_AUTOLINK.test(tag) ? tag : `\\${tag}`,
    );
}

function protectWordUnderscores(text: string): string {
    return text.replace(/([\p{L}\p{N}])_(?=[\p{L}\p{N}])/gu, "$1\\_");
}

function whatsappToCommonMark(text: string): string {
    return text
        .replace(/(?<![*\w])\*(?!\s)([^*\n]+?)(?<!\s)\*(?![*\w])/g, "**$1**")
        .replace(/(?<![_\w])_(?!\s)([^_\n]+?)(?<!\s)_(?![_\w])/g, "*$1*")
        .replace(/(?<![~\w])~(?!\s)([^~\n]+?)(?<!\s)~(?![~\w])/g, "~~$1~~");
}

function transformInline(text: string, dialect: ChatDialect): string {
    let output = "";
    let index = 0;
    while (index < text.length) {
        if (text[index] !== "`") {
            const next = text.indexOf("`", index);
            const end = next === -1 ? text.length : next;
            const segment = text.slice(index, end);
            const converted = dialect === "whatsapp" ? whatsappToCommonMark(segment) : segment;
            output += protectWordUnderscores(escapeHtmlTag(converted));
            index = end;
            continue;
        }
        let run = 0;
        while (text[index + run] === "`") run += 1;
        const ticks = "`".repeat(run);
        const close = text.indexOf(ticks, index + run);
        if (close === -1) {
            output += text.slice(index);
            break;
        }
        output += text.slice(index, close + run);
        index = close + run;
    }
    return output;
}

function transformLine(
    line: string,
    previous: string,
    inFence: boolean,
    dialect: ChatDialect,
): string {
    if (inFence) return line;
    let next = line;
    if (/^ {4,}\S/.test(next)) {
        next = `\u00A0\u00A0\u00A0\u00A0${next.slice(4)}`;
    }
    if (SETEXT.test(next) && previous.trim() !== "" && !LIST_ITEM.test(previous)) {
        next = `${next}\u200B`;
    }
    return transformInline(next, dialect);
}

export function prepareMessageSource(source: string, dialect: ChatDialect): string {
    const lines = source.replace(/\r\n?/g, "\n").split("\n");
    const output: string[] = [];
    let fence: string | null = null;
    for (let index = 0; index < lines.length; index += 1) {
        const line = lines[index] ?? "";
        const trimmed = line.trimStart();
        const match = FENCE.exec(trimmed);
        if (fence !== null) {
            if (match !== null && match[1] !== undefined && match[1].startsWith(fence.charAt(0))) {
                fence = null;
            }
            output.push(line);
            continue;
        }
        if (match !== null) {
            fence = match[1] ?? null;
            output.push(line);
            continue;
        }
        output.push(transformLine(line, lines[index - 1] ?? "", false, dialect));
    }
    return output.join("\n");
}

type Node = {
    type?: string;
    value?: string;
    children?: Node[];
};

function htmlToText(node: Node): void {
    if (node.type === "html" && typeof node.value === "string") {
        node.type = "text";
        return;
    }
    for (const child of node.children ?? []) htmlToText(child);
}

export function remarkChatDialect() {
    return (tree: Node): void => {
        htmlToText(tree);
    };
}
