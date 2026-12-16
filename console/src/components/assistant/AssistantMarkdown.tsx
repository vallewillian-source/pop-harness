import { Fragment, type ReactNode } from "react";

type ListItem = {
    level: number;
    ordered: boolean;
    text: string;
};

type Align = "left" | "center" | "right";

type Block =
    | { kind: "heading"; level: number; text: string }
    | { kind: "paragraph"; text: string }
    | { kind: "code"; lang: string; text: string }
    | { kind: "quote"; lines: string[] }
    | { kind: "hr" }
    | { kind: "list"; items: ListItem[] }
    | { kind: "table"; header: string[]; aligns: Align[]; rows: string[][] };

function isSafeUrl(url: string): boolean {
    const trimmed = url.trim();
    return /^https?:\/\//i.test(trimmed) || /^mailto:/i.test(trimmed);
}

function isExternalUrl(url: string): boolean {
    return /^https?:\/\//i.test(url.trim());
}

function isAlphaNumeric(ch: string): boolean {
    return /[A-Za-z0-9]/.test(ch);
}

function inline(text: string, keyPrefix: string): ReactNode[] {
    const parts: ReactNode[] = [];
    let keyIndex = 0;
    const nextKey = (kind: string): string => {
        const key = `${keyPrefix}-${kind}${keyIndex}`;
        keyIndex += 1;
        return key;
    };
    const pushText = (value: string): void => {
        if (value === "") return;
        const segments = value.split("\n");
        segments.forEach((segment, segmentIndex) => {
            if (segmentIndex > 0) parts.push(<br key={nextKey("br")} />);
            if (segment !== "") parts.push(segment);
        });
    };
    const pushInline = (value: string): void => {
        for (const node of inline(value, nextKey("n"))) parts.push(node);
    };

    let index = 0;
    while (index < text.length) {
        const ch = text[index] ?? "";

        if (ch === "`") {
            const close = text.indexOf("`", index + 1);
            if (close > index + 1) {
                parts.push(<code key={nextKey("c")}>{text.slice(index + 1, close)}</code>);
                index = close + 1;
                continue;
            }
            pushText("`");
            index += 1;
            continue;
        }

        if (ch === "[") {
            const match = /^\[([^\]]*)\]\(([^)\s]+)\)/.exec(text.slice(index));
            if (match !== null) {
                const label = match[1] ?? "";
                const url = (match[2] ?? "").trim();
                if (isSafeUrl(url)) {
                    const externalProps = isExternalUrl(url)
                        ? { target: "_blank", rel: "noopener noreferrer" }
                        : {};
                    parts.push(
                        <a key={nextKey("a")} href={url} {...externalProps}>
                            {inline(label, nextKey("l"))}
                        </a>,
                    );
                } else {
                    pushInline(label);
                }
                index += match[0].length;
                continue;
            }
            pushText("[");
            index += 1;
            continue;
        }

        if ((ch === "*" || ch === "_") && text[index + 1] === ch) {
            const marker = ch.repeat(2);
            const close = text.indexOf(marker, index + 2);
            if (close > index + 2) {
                parts.push(
                    <strong key={nextKey("b")}>
                        {inline(text.slice(index + 2, close), nextKey("b"))}
                    </strong>,
                );
                index = close + 2;
                continue;
            }
            pushText(marker);
            index += 2;
            continue;
        }

        if (ch === "~" && text[index + 1] === "~") {
            const close = text.indexOf("~~", index + 2);
            if (close > index + 2) {
                parts.push(
                    <del key={nextKey("s")}>{inline(text.slice(index + 2, close), nextKey("s"))}</del>,
                );
                index = close + 2;
                continue;
            }
            pushText("~~");
            index += 2;
            continue;
        }

        if (ch === "*" || ch === "_") {
            const before = index > 0 ? (text[index - 1] ?? "") : "";
            if (ch === "_" && isAlphaNumeric(before)) {
                pushText(ch);
                index += 1;
                continue;
            }
            const close = text.indexOf(ch, index + 1);
            if (close > index + 1) {
                const after = close + 1 < text.length ? (text[close + 1] ?? "") : "";
                if (ch === "_" && isAlphaNumeric(after)) {
                    pushText(ch);
                    index += 1;
                    continue;
                }
                parts.push(
                    <em key={nextKey("i")}>{inline(text.slice(index + 1, close), nextKey("i"))}</em>,
                );
                index = close + 1;
                continue;
            }
            pushText(ch);
            index += 1;
            continue;
        }

        let end = index + 1;
        while (end < text.length) {
            const next = text[end] ?? "";
            if (next === "`" || next === "*" || next === "_" || next === "~" || next === "[") break;
            end += 1;
        }
        pushText(text.slice(index, end));
        index = end;
    }
    return parts;
}

const FENCE = "```";

function isFenceLine(line: string): boolean {
    return line.trimStart().startsWith(FENCE);
}

function headingMatch(line: string): { level: number; text: string } | null {
    const match = /^ {0,3}(#{1,4})\s+(.*\S)\s*$/.exec(line);
    if (match === null) return null;
    const level = (match[1] ?? "#").length;
    const text = (match[2] ?? "").replace(/\s+#+$/, "").trim();
    if (text === "") return null;
    return { level, text };
}

function isHrLine(line: string): boolean {
    return /^\s{0,3}([-*_])\1{2,}\s*$/.test(line);
}

function quoteMatch(line: string): string | null {
    const match = /^\s{0,3}>\s?(.*)$/.exec(line);
    return match === null ? null : (match[1] ?? "");
}

function listMatch(line: string): ListItem | null {
    const unordered = /^(\s*)(?:[-*•])\s+(.*)$/.exec(line);
    const ordered = /^(\s*)\d+[.)]\s+(.*)$/.exec(line);
    const match = ordered ?? unordered;
    if (match === null) return null;
    const indent = (match[1] ?? "").replace(/\t/g, "  ").length;
    const level = indent >= 4 ? 2 : indent >= 2 ? 1 : 0;
    return { level, ordered: ordered !== null, text: (match[2] ?? "").trim() };
}

function splitRow(line: string): string[] {
    let trimmed = line.trim();
    if (trimmed.startsWith("|")) trimmed = trimmed.slice(1);
    if (trimmed.endsWith("|")) trimmed = trimmed.slice(0, -1);
    return trimmed.split("|").map((cell) => cell.trim());
}

function separatorAligns(line: string): Align[] | null {
    if (!line.includes("-")) return null;
    const cells = splitRow(line);
    if (cells.length === 0) return null;
    const aligns: Align[] = [];
    for (const cell of cells) {
        if (!/^:?-{1,}:?$/.test(cell)) return null;
        if (cell.startsWith(":") && cell.endsWith(":")) aligns.push("center");
        else if (cell.endsWith(":")) aligns.push("right");
        else aligns.push("left");
    }
    return aligns;
}

function isTableStart(line: string, nextLine: string | undefined): boolean {
    if (nextLine === undefined || !line.includes("|")) return false;
    const aligns = separatorAligns(nextLine);
    if (aligns === null) return false;
    return splitRow(line).length === aligns.length;
}

function isBlockStart(line: string, nextLine: string | undefined): boolean {
    if (line.trim() === "") return true;
    if (isFenceLine(line)) return true;
    if (headingMatch(line) !== null) return true;
    if (isHrLine(line)) return true;
    if (quoteMatch(line) !== null) return true;
    if (listMatch(line) !== null) return true;
    return isTableStart(line, nextLine);
}

function parseBlocks(markdown: string): Block[] {
    const lines = markdown.split(/\r?\n/);
    const blocks: Block[] = [];
    let index = 0;

    while (index < lines.length) {
        const line = lines[index] ?? "";

        if (line.trim() === "") {
            index += 1;
            continue;
        }

        if (isFenceLine(line)) {
            const info = line.trimStart().slice(FENCE.length).trim();
            const lang = info.split(/\s+/)[0] ?? "";
            const body: string[] = [];
            index += 1;
            while (index < lines.length && !isFenceLine(lines[index] ?? "")) {
                body.push(lines[index] ?? "");
                index += 1;
            }
            if (index < lines.length) index += 1;
            blocks.push({ kind: "code", lang, text: body.join("\n") });
            continue;
        }

        const heading = headingMatch(line);
        if (heading !== null) {
            blocks.push({ kind: "heading", level: heading.level, text: heading.text });
            index += 1;
            continue;
        }

        if (isHrLine(line)) {
            blocks.push({ kind: "hr" });
            index += 1;
            continue;
        }

        if (quoteMatch(line) !== null) {
            const quoted: string[] = [];
            while (index < lines.length) {
                const stripped = quoteMatch(lines[index] ?? "");
                if (stripped === null) break;
                quoted.push(stripped);
                index += 1;
            }
            blocks.push({ kind: "quote", lines: quoted });
            continue;
        }

        if (
            line.includes("|") &&
            index + 1 < lines.length &&
            isTableStart(line, lines[index + 1])
        ) {
            const aligns = separatorAligns(lines[index + 1] ?? "") ?? [];
            const header = splitRow(line);
            index += 2;
            const rows: string[][] = [];
            while (index < lines.length) {
                const rowLine = lines[index] ?? "";
                if (rowLine.trim() === "" || !rowLine.includes("|")) break;
                rows.push(splitRow(rowLine));
                index += 1;
            }
            blocks.push({ kind: "table", header, aligns, rows });
            continue;
        }

        if (listMatch(line) !== null) {
            const items: ListItem[] = [];
            while (index < lines.length) {
                const item = listMatch(lines[index] ?? "");
                if (item === null) break;
                items.push(item);
                index += 1;
            }
            blocks.push({ kind: "list", items });
            continue;
        }

        const paragraph: string[] = [line.trim()];
        index += 1;
        while (index < lines.length) {
            const next = lines[index] ?? "";
            if (next.trim() === "") break;
            if (isBlockStart(next, lines[index + 1])) break;
            paragraph.push(next.trim());
            index += 1;
        }
        blocks.push({ kind: "paragraph", text: paragraph.join("\n") });
    }
    return blocks;
}

function renderList(
    items: ListItem[],
    start: number,
    level: number,
    keyPrefix: string,
): { node: ReactNode; next: number } {
    const ordered = items[start]?.ordered ?? false;
    const entries: ReactNode[] = [];
    let index = start;
    let entryIndex = 0;
    while (index < items.length) {
        const item = items[index];
        if (item === undefined) break;
        if (item.level !== level) break;
        if (item.ordered !== ordered) break;
        const itemKey = `${keyPrefix}-${entryIndex}`;
        const content = inline(item.text, itemKey);
        index += 1;
        let children: ReactNode = null;
        const following = items[index];
        if (following !== undefined && following.level > level) {
            const nested = renderList(items, index, following.level, `${itemKey}-sub`);
            children = nested.node;
            index = nested.next;
        }
        entries.push(
            <li key={itemKey}>
                {content}
                {children}
            </li>,
        );
        entryIndex += 1;
    }
    const Tag = ordered ? "ol" : "ul";
    return { node: <Tag key={keyPrefix}>{entries}</Tag>, next: index };
}

function renderListBlock(items: ListItem[], keyPrefix: string): ReactNode {
    const nodes: ReactNode[] = [];
    let index = 0;
    let segment = 0;
    while (index < items.length) {
        const first = items[index];
        if (first === undefined) break;
        const rendered = renderList(items, index, first.level, `${keyPrefix}-${segment}`);
        nodes.push(<Fragment key={`${keyPrefix}-${segment}`}>{rendered.node}</Fragment>);
        index = rendered.next > index ? rendered.next : index + 1;
        segment += 1;
    }
    return <>{nodes}</>;
}

function headingTag(level: number): "h4" | "h5" | "h6" {
    if (level <= 1) return "h4";
    if (level === 2) return "h5";
    return "h6";
}

function renderBlock(block: Block, index: number): ReactNode {
    const key = `b-${index}`;
    if (block.kind === "heading") {
        const Tag = headingTag(block.level);
        return (
            <Tag key={key} className={`poph-assistant__md-heading poph-assistant__md-heading--${block.level}`}>
                {inline(block.text, key)}
            </Tag>
        );
    }
    if (block.kind === "code") {
        return (
            <pre key={key} className="poph-assistant__md-pre" data-language={block.lang || undefined}>
                <code>{block.text}</code>
            </pre>
        );
    }
    if (block.kind === "quote") {
        return (
            <blockquote key={key} className="poph-assistant__md-quote">
                {parseBlocks(block.lines.join("\n")).map((inner, innerIndex) =>
                    renderBlock(inner, innerIndex),
                )}
            </blockquote>
        );
    }
    if (block.kind === "hr") {
        return <hr key={key} className="poph-assistant__md-hr" />;
    }
    if (block.kind === "list") {
        return <Fragment key={key}>{renderListBlock(block.items, key)}</Fragment>;
    }
    if (block.kind === "table") {
        return (
            <div key={key} className="poph-assistant__md-table">
                <table>
                    <thead>
                        <tr>
                            {block.header.map((cell, cellIndex) => (
                                <th
                                    key={`${key}-h-${cellIndex}`}
                                    style={{ textAlign: block.aligns[cellIndex] ?? "left" }}
                                >
                                    {inline(cell, `${key}-h-${cellIndex}`)}
                                </th>
                            ))}
                        </tr>
                    </thead>
                    <tbody>
                        {block.rows.map((row, rowIndex) => (
                            <tr key={`${key}-r-${rowIndex}`}>
                                {block.header.map((_, cellIndex) => (
                                    <td
                                        key={`${key}-r-${rowIndex}-${cellIndex}`}
                                        style={{ textAlign: block.aligns[cellIndex] ?? "left" }}
                                    >
                                        {inline(row[cellIndex] ?? "", `${key}-r-${rowIndex}-${cellIndex}`)}
                                    </td>
                                ))}
                            </tr>
                        ))}
                    </tbody>
                </table>
            </div>
        );
    }
    return (
        <p key={key} className="poph-assistant__md-paragraph">
            {inline(block.text, key)}
        </p>
    );
}

export function AssistantMarkdown({ text }: { text: string }) {
    if (text.trim() === "") return null;
    const blocks = parseBlocks(text);
    return (
        <div className="poph-assistant__md">
            {blocks.map((block, index) => renderBlock(block, index))}
        </div>
    );
}


