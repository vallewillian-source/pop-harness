import type { Root } from "mdast";
import remarkBreaks from "remark-breaks";
import remarkGfm from "remark-gfm";
import remarkParse from "remark-parse";
import { unified } from "unified";
import {
    prepareMessageSource,
    remarkChatDialect,
    type ChatDialect,
} from "@console/components/inbox/message/remarkChatDialect";

export type { ChatDialect };

const BULLET_LINE = /^(\s*)•\s+/;
const FENCE_LINE = /^(`{3,}|~{3,})/;

function parseCommonMark(source: string): Root {
    return unified()
        .use(remarkParse)
        .use(remarkGfm, { singleTilde: false })
        .use(remarkBreaks)
        .parse(source) as Root;
}

function normalizeBotSource(source: string): string {
    const lines = source.replace(/\r\n?/g, "\n").split("\n");
    const output: string[] = [];
    let fence: string | null = null;
    for (const line of lines) {
        const trimmed = line.trimStart();
        const match = FENCE_LINE.exec(trimmed);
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
        output.push(line.replace(BULLET_LINE, "$1- "));
    }
    return output.join("\n");
}

export function parseChatMarkdown(source: string, dialect: ChatDialect = "markdown"): Root {
    const tree = parseCommonMark(prepareMessageSource(source, dialect));
    const transform = remarkChatDialect() as unknown as (node: Root) => void;
    transform(tree);
    return tree;
}

export function parseBotMarkdown(source: string): Root {
    return parseCommonMark(normalizeBotSource(source));
}
