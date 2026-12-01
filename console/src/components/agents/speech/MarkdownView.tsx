import { Fragment, type ReactNode } from "react";

type Block =
    | { kind: "heading"; level: 1 | 2 | 3; text: string }
    | { kind: "paragraph"; text: string }
    | { kind: "list"; ordered: boolean; items: string[] };

function inline(text: string, keyPrefix: string): ReactNode[] {
    const parts: ReactNode[] = [];
    const pattern = /(\*\*[^*]+\*\*|`[^`]+`)/g;
    let last = 0;
    let match = pattern.exec(text);
    let index = 0;
    while (match !== null) {
        if (match.index > last) parts.push(text.slice(last, match.index));
        const token = match[0];
        if (token.startsWith("**")) {
            parts.push(<strong key={`${keyPrefix}-b${index}`}>{token.slice(2, -2)}</strong>);
        } else {
            parts.push(<code key={`${keyPrefix}-c${index}`}>{token.slice(1, -1)}</code>);
        }
        last = match.index + token.length;
        index += 1;
        match = pattern.exec(text);
    }
    if (last < text.length) parts.push(text.slice(last));
    return parts;
}

function parse(markdown: string): Block[] {
    const blocks: Block[] = [];
    let paragraph: string[] = [];
    let list: { ordered: boolean; items: string[] } | null = null;

    const flushParagraph = () => {
        if (paragraph.length === 0) return;
        blocks.push({ kind: "paragraph", text: paragraph.join(" ") });
        paragraph = [];
    };

    const flushList = () => {
        if (list === null) return;
        blocks.push({ kind: "list", ordered: list.ordered, items: list.items });
        list = null;
    };

    for (const raw of markdown.split(/\r?\n/)) {
        const line = raw.trim();
        if (line === "") {
            flushParagraph();
            flushList();
            continue;
        }
        const heading = /^(#{1,3})\s+(.*)$/.exec(line);
        if (heading !== null) {
            flushParagraph();
            flushList();
            const level = heading[1]?.length ?? 1;
            blocks.push({
                kind: "heading",
                level: level as 1 | 2 | 3,
                text: heading[2]?.trim() ?? "",
            });
            continue;
        }
        const ordered = /^\d+[.)]\s+(.*)$/.exec(line);
        const bullet = /^[-*]\s+(.*)$/.exec(line);
        if (ordered !== null || bullet !== null) {
            flushParagraph();
            const isOrdered = ordered !== null;
            if (list === null || list.ordered !== isOrdered) {
                flushList();
                list = { ordered: isOrdered, items: [] };
            }
            list.items.push((ordered ?? bullet)?.[1]?.trim() ?? "");
            continue;
        }
        flushList();
        paragraph.push(line);
    }
    flushParagraph();
    flushList();
    return blocks;
}

export function MarkdownView({ markdown }: { markdown: string }) {
    const blocks = parse(markdown);
    return (
        <div className="poph-sp__md">
            {blocks.map((block, index) => {
                if (block.kind === "heading") {
                    const Tag = block.level === 1 ? "h3" : block.level === 2 ? "h4" : "h5";
                    return (
                        <Tag
                            key={`h-${index}`}
                            className={`poph-sp__md-heading poph-sp__md-heading--${block.level}`}
                        >
                            {inline(block.text, `h-${index}`)}
                        </Tag>
                    );
                }
                if (block.kind === "list") {
                    const Tag = block.ordered ? "ol" : "ul";
                    return (
                        <Tag key={`l-${index}`} className="poph-sp__md-list">
                            {block.items.map((item, itemIndex) => (
                                <li key={`l-${index}-${itemIndex}`}>
                                    {inline(item, `l-${index}-${itemIndex}`)}
                                </li>
                            ))}
                        </Tag>
                    );
                }
                return (
                    <p key={`p-${index}`} className="poph-sp__md-paragraph">
                        {inline(block.text, `p-${index}`).map((node, nodeIndex) => (
                            <Fragment key={`p-${index}-${nodeIndex}`}>{node}</Fragment>
                        ))}
                    </p>
                );
            })}
        </div>
    );
}
