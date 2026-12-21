import { useMemo, type ReactNode } from "react";
import { StyleSheet, Text, View, type TextStyle } from "react-native";
import type {
    AlignType,
    Definition,
    List,
    ListItem,
    PhrasingContent,
    Root,
    RootContent,
    Table,
    TableRow,
} from "mdast";
import { fontFamilies, radii, spacing, typography, useTheme, type ThemeTokens } from "../theme";
import { openExternalLink, safeLinkTarget } from "./links";

export type MarkdownVariant = "chat" | "bot";

type RenderContext = {
    styles: MarkdownStyles;
    variant: MarkdownVariant;
    definitions: Map<string, Definition>;
    quote: boolean;
    compact: boolean;
};

type RenderBlockOptions = {
    compact?: boolean;
    quote?: boolean;
};

function headingStyle(size: number, lineHeight: number, color: string): TextStyle {
    return {
        fontFamily: fontFamilies.sansSemibold,
        fontWeight: "600",
        fontSize: size,
        lineHeight: lineHeight,
        color: color,
        marginTop: spacing.md,
        marginBottom: spacing.sm,
    };
}

function createMarkdownStyles(tokens: ThemeTokens, variant: MarkdownVariant) {
    const bodyColor = variant === "chat" ? tokens.pophTextPrimary : tokens.pophTextSecondary;
    const quoteColor = variant === "chat" ? tokens.popTextSecondary : tokens.pophTextMutedStrong;
    const codeBackground =
        variant === "chat" ? tokens.popSurfacePanelChip : tokens.popSurfacePanelField;
    const inlineCodeBase: TextStyle = {
        fontFamily: fontFamilies.monoRegular,
        fontSize: 12,
        lineHeight: 17,
        color: tokens.pophTextPrimary,
        backgroundColor: codeBackground,
        borderRadius: radii.chip,
        paddingHorizontal: spacing.xs,
    };
    const inlineCode: TextStyle =
        variant === "bot"
            ? { ...inlineCodeBase, borderWidth: 1, borderColor: tokens.pophLine }
            : inlineCodeBase;
    const codeBlock =
        variant === "chat"
            ? {
                  marginBottom: spacing.md,
                  borderRadius: radii.item,
                  backgroundColor: codeBackground,
                  paddingVertical: spacing.md,
                  paddingHorizontal: spacing.lg,
              }
            : {
                  marginBottom: spacing.md,
                  borderRadius: radii.control,
                  borderWidth: 1,
                  borderColor: tokens.pophLine,
                  backgroundColor: codeBackground,
                  paddingVertical: spacing.md,
                  paddingHorizontal: spacing.lg,
              };
    return StyleSheet.create({
        container: {
            minWidth: 0,
        },
        paragraph: {
            ...typography.bodyMd,
            color: bodyColor,
            marginBottom: spacing.md,
        },
        paragraphCompact: {
            marginBottom: spacing.xs,
        },
        paragraphQuote: {
            color: quoteColor,
        },
        strong: {
            fontFamily: fontFamilies.sansBold,
            fontWeight: "700",
            ...(variant === "bot" ? { color: tokens.pophTextPrimary } : {}),
        },
        emphasis: {
            fontStyle: "italic",
        },
        delete: {
            textDecorationLine: "line-through",
        },
        inlineCode,
        codeBlock,
        codeText: {
            ...typography.monoBody,
            fontSize: 12,
            lineHeight: 17,
            color: tokens.pophTextPrimary,
        },
        link: {
            color: tokens.popInfoStrong,
            textDecorationLine: "underline",
        },
        plainLink: {
            color: bodyColor,
        },
        imageText: {
            color: bodyColor,
        },
        heading1: headingStyle(
            variant === "chat" ? 16 : 15,
            variant === "chat" ? 21 : 20,
            tokens.pophTextPrimary,
        ),
        heading2: headingStyle(
            variant === "chat" ? 15 : 14,
            variant === "chat" ? 20 : 19,
            tokens.pophTextPrimary,
        ),
        heading3: headingStyle(variant === "chat" ? 14 : 13, 18, tokens.pophTextPrimary),
        heading4: headingStyle(
            13,
            17,
            tokens.pophTextPrimary,
        ),
        blockquote: {
            marginBottom: spacing.md,
            paddingLeft: spacing.md,
            borderLeftWidth: 3,
            borderLeftColor: variant === "chat" ? tokens.pophAccentInk : tokens.pophLineStrong,
        },
        hr: {
            height: 1,
            backgroundColor: tokens.pophLine,
            marginVertical: spacing.md,
        },
        list: {
            marginBottom: spacing.md,
        },
        listCompact: {
            marginBottom: spacing.xs,
        },
        listItem: {
            flexDirection: "row",
            alignItems: "flex-start",
            marginBottom: spacing.xs,
        },
        listMarker: {
            ...typography.bodyMd,
            color: bodyColor,
            minWidth: 18,
            marginRight: spacing.xs,
        },
        listItemBody: {
            flex: 1,
            minWidth: 0,
        },
        table: {
            marginBottom: spacing.md,
            borderWidth: 1,
            borderColor: tokens.pophLine,
            borderRadius: radii.item,
            overflow: "hidden",
        },
        tableRow: {
            flexDirection: "row",
            alignItems: "stretch",
        },
        tableHeaderRow: {
            backgroundColor: tokens.popSurfacePanelChip,
        },
        tableCell: {
            flex: 1,
            ...typography.bodySm,
            color: tokens.pophTextPrimary,
            paddingVertical: spacing.sm,
            paddingHorizontal: spacing.md,
            borderColor: tokens.pophLine,
            borderRightWidth: 1,
            borderBottomWidth: 1,
        },
        tableHeaderCell: {
            fontFamily: fontFamilies.sansSemibold,
            fontWeight: "600",
        },
    });
}

type MarkdownStyles = ReturnType<typeof createMarkdownStyles>;

function collectDefinitions(node: unknown): Map<string, Definition> {
    const definitions = new Map<string, Definition>();
    const visit = (value: unknown): void => {
        if (typeof value !== "object" || value === null) return;
        const candidate = value as { type?: string; identifier?: string; children?: unknown };
        if (candidate.type === "definition" && typeof candidate.identifier === "string") {
            definitions.set(candidate.identifier.toLowerCase(), value as Definition);
        }
        if (Array.isArray(candidate.children)) {
            for (const child of candidate.children) visit(child);
        }
    };
    visit(node);
    return definitions;
}

function renderLink(
    url: string,
    children: readonly PhrasingContent[],
    key: string,
    ctx: RenderContext,
): ReactNode {
    const target = safeLinkTarget(url);
    if (target === null) {
        return (
            <Text key={key} style={ctx.styles.plainLink}>
                {renderInline(children, ctx)}
            </Text>
        );
    }
    return (
        <Text
            key={key}
            style={ctx.styles.link}
            role="link"
            onPress={() => {
                void openExternalLink(target);
            }}
        >
            {renderInline(children, ctx)}
        </Text>
    );
}

function renderImage(
    alt: string | null | undefined,
    url: string,
    key: string,
    ctx: RenderContext,
): ReactNode {
    const target = safeLinkTarget(url);
    const hasAlt = typeof alt === "string" && alt !== "";
    if (target === null) {
        return (
            <Text key={key} style={ctx.styles.imageText}>
                {hasAlt ? alt : "image"}
            </Text>
        );
    }
    return (
        <Text
            key={key}
            style={ctx.styles.link}
            role="link"
            onPress={() => {
                void openExternalLink(target);
            }}
        >
            {hasAlt ? alt : target}
        </Text>
    );
}

function renderUnknownInline(
    node: { children?: PhrasingContent[]; value?: string },
    key: string,
    ctx: RenderContext,
): ReactNode {
    if (typeof node.value === "string") {
        return <Text key={key}>{node.value}</Text>;
    }
    if (Array.isArray(node.children)) {
        return <Text key={key}>{renderInline(node.children, ctx)}</Text>;
    }
    return null;
}

function renderInlineNode(node: PhrasingContent, key: string, ctx: RenderContext): ReactNode {
    switch (node.type) {
        case "text":
            return node.value;
        case "strong":
            return (
                <Text key={key} style={ctx.styles.strong}>
                    {renderInline(node.children, ctx)}
                </Text>
            );
        case "emphasis":
            return (
                <Text key={key} style={ctx.styles.emphasis}>
                    {renderInline(node.children, ctx)}
                </Text>
            );
        case "delete":
            return (
                <Text key={key} style={ctx.styles.delete}>
                    {renderInline(node.children, ctx)}
                </Text>
            );
        case "inlineCode":
            return (
                <Text key={key} style={ctx.styles.inlineCode}>
                    {node.value}
                </Text>
            );
        case "break":
            return <Text key={key}>{"\n"}</Text>;
        case "link":
            return renderLink(node.url, node.children, key, ctx);
        case "linkReference": {
            const definition = ctx.definitions.get(node.identifier.toLowerCase());
            if (definition === undefined) {
                return (
                    <Text key={key} style={ctx.styles.plainLink}>
                        {renderInline(node.children, ctx)}
                    </Text>
                );
            }
            return renderLink(definition.url, node.children, key, ctx);
        }
        case "image":
            return renderImage(node.alt, node.url, key, ctx);
        case "imageReference": {
            const definition = ctx.definitions.get(node.identifier.toLowerCase());
            if (definition === undefined) {
                return (
                    <Text key={key} style={ctx.styles.imageText}>
                        {node.alt === undefined || node.alt === null || node.alt === ""
                            ? "image"
                            : node.alt}
                    </Text>
                );
            }
            return renderImage(node.alt, definition.url, key, ctx);
        }
        case "html":
            return <Text key={key}>{node.value}</Text>;
        case "footnoteReference":
            return <Text key={key}>{`[^${node.identifier}]`}</Text>;
        default:
            return renderUnknownInline(
                node as unknown as { children?: PhrasingContent[]; value?: string },
                key,
                ctx,
            );
    }
}

function renderInline(nodes: readonly PhrasingContent[], ctx: RenderContext): ReactNode[] {
    return nodes.map((node, index) => renderInlineNode(node, `${node.type}-${index}`, ctx));
}

function renderListItem(
    item: ListItem,
    key: string,
    ctx: RenderContext,
    number: number | null,
): ReactNode {
    const checked = typeof item.checked === "boolean" ? item.checked : null;
    const marker = checked === null ? (number === null ? "•" : `${number}.`) : checked ? "☑" : "☐";
    return (
        <View key={key} style={ctx.styles.listItem}>
            <Text
                style={ctx.styles.listMarker}
                role={checked === null ? undefined : "checkbox"}
                aria-checked={checked === null ? undefined : checked}
            >
                {marker}
            </Text>
            <View style={ctx.styles.listItemBody}>
                {renderBlocks(item.children, ctx, `${key}-c`, { compact: true })}
            </View>
        </View>
    );
}

function renderList(node: List, key: string, ctx: RenderContext): ReactNode {
    const ordered = node.ordered === true;
    const start = ordered && typeof node.start === "number" ? node.start : 1;
    return (
        <View key={key} style={[ctx.styles.list, ctx.compact ? ctx.styles.listCompact : undefined]}>
            {node.children.map((item, index) =>
                renderListItem(item, `${key}-i${index}`, ctx, ordered ? start + index : null),
            )}
        </View>
    );
}

function alignStyle(align: AlignType | undefined): TextStyle {
    if (align === "center") return { textAlign: "center" };
    if (align === "right") return { textAlign: "right" };
    return { textAlign: "left" };
}

function renderTableRow(
    row: TableRow,
    key: string,
    ctx: RenderContext,
    header: boolean,
    aligns: readonly AlignType[],
): ReactNode {
    return (
        <View
            key={key}
            style={[ctx.styles.tableRow, header ? ctx.styles.tableHeaderRow : undefined]}
            role="row"
        >
            {row.children.map((cell, cellIndex) => (
                <Text
                    key={`${key}-c${cellIndex}`}
                    style={[
                        ctx.styles.tableCell,
                        header ? ctx.styles.tableHeaderCell : undefined,
                        alignStyle(aligns[cellIndex]),
                    ]}
                    role={header ? "columnheader" : "cell"}
                >
                    {renderInline(cell.children, ctx)}
                </Text>
            ))}
        </View>
    );
}

function renderTable(node: Table, key: string, ctx: RenderContext): ReactNode {
    const aligns = node.align ?? [];
    return (
        <View key={key} style={ctx.styles.table} role="table" testID="markdown-table">
            {node.children.map((row, rowIndex) =>
                renderTableRow(row, `${key}-r${rowIndex}`, ctx, rowIndex === 0, aligns),
            )}
        </View>
    );
}

function renderBlock(node: RootContent, key: string, ctx: RenderContext): ReactNode {
    switch (node.type) {
        case "paragraph":
            return (
                <Text
                    key={key}
                    style={[
                        ctx.styles.paragraph,
                        ctx.compact ? ctx.styles.paragraphCompact : undefined,
                        ctx.quote ? ctx.styles.paragraphQuote : undefined,
                    ]}
                >
                    {renderInline(node.children, ctx)}
                </Text>
            );
        case "heading": {
            const style =
                node.depth === 1
                    ? ctx.styles.heading1
                    : node.depth === 2
                      ? ctx.styles.heading2
                      : node.depth === 3
                        ? ctx.styles.heading3
                        : ctx.styles.heading4;
            return (
                <Text key={key} style={style} role="heading">
                    {renderInline(node.children, ctx)}
                </Text>
            );
        }
        case "code":
            return (
                <View
                    key={key}
                    style={ctx.styles.codeBlock}
                    testID={node.lang ? `markdown-code-${node.lang}` : "markdown-code"}
                >
                    <Text style={ctx.styles.codeText}>{node.value}</Text>
                </View>
            );
        case "blockquote":
            return (
                <View key={key} style={ctx.styles.blockquote}>
                    {renderBlocks(node.children, ctx, `${key}-q`, { quote: true })}
                </View>
            );
        case "list":
            return renderList(node, key, ctx);
        case "table":
            return renderTable(node, key, ctx);
        case "thematicBreak":
            return <View key={key} style={ctx.styles.hr} testID="markdown-hr" />;
        case "definition":
            return null;
        case "html":
            return (
                <Text
                    key={key}
                    style={[
                        ctx.styles.paragraph,
                        ctx.compact ? ctx.styles.paragraphCompact : undefined,
                        ctx.quote ? ctx.styles.paragraphQuote : undefined,
                    ]}
                >
                    {node.value}
                </Text>
            );
        default: {
            const fallback = node as unknown as { children?: RootContent[]; value?: string };
            if (typeof fallback.value === "string") {
                return (
                    <Text key={key} style={ctx.styles.paragraph}>
                        {fallback.value}
                    </Text>
                );
            }
            if (Array.isArray(fallback.children)) {
                return (
                    <View key={key} style={ctx.styles.container}>
                        {renderBlocks(fallback.children, ctx, key)}
                    </View>
                );
            }
            return null;
        }
    }
}

function renderBlocks(
    nodes: readonly RootContent[],
    ctx: RenderContext,
    keyPrefix: string,
    options?: RenderBlockOptions,
): ReactNode[] {
    const next = options === undefined ? ctx : { ...ctx, ...options };
    return nodes.map((node, index) => renderBlock(node, `${keyPrefix}-${index}`, next));
}

export type MarkdownDocumentProps = {
    root: Root;
    variant: MarkdownVariant;
};

export function MarkdownDocument({ root, variant }: MarkdownDocumentProps) {
    const { tokens } = useTheme();
    const styles = useMemo(() => createMarkdownStyles(tokens, variant), [tokens, variant]);
    const definitions = useMemo(() => collectDefinitions(root), [root]);
    const ctx: RenderContext = {
        styles,
        variant,
        definitions,
        quote: false,
        compact: false,
    };
    return <View style={styles.container}>{renderBlocks(root.children, ctx, "root")}</View>;
}
