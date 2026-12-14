import { useMemo, useState, type ReactNode } from "react";
import ReactMarkdown, { type Components } from "react-markdown";
import remarkBreaks from "remark-breaks";
import remarkGfm from "remark-gfm";
import { useI18n } from "../../../i18n";
import "../../../styles/message-markdown.css";
import { prepareMessageSource, remarkChatDialect, type ChatDialect } from "./remarkChatDialect";

const ALLOWED_SCHEME = /^(https?:|mailto:|tel:)/i;

export function safeLinkTarget(href: string | undefined): string | null {
    if (href === undefined) return null;
    const clean = href.trim();
    if (clean === "" || !ALLOWED_SCHEME.test(clean)) return null;
    if (/[\u0000-\u001F\u007F]/.test(clean)) return null;
    return clean;
}

type MarkdownNode = {
    children?: MarkdownNode[];
    value?: string;
};

function textOf(node: MarkdownNode | undefined): string {
    if (node === undefined) return "";
    if (typeof node.value === "string") return node.value;
    return (node.children ?? []).map(textOf).join("");
}

function reactText(children: ReactNode): string {
    if (typeof children === "string" || typeof children === "number") return String(children);
    if (Array.isArray(children)) return children.map(reactText).join("");
    if (children !== null && typeof children === "object" && "props" in children) {
        const props = (children as { props?: { children?: ReactNode } }).props;
        return reactText(props?.children);
    }
    return "";
}

function CodeBlock({
    children,
    node,
}: {
    children?: ReactNode;
    node?: MarkdownNode;
}) {
    const { translate: t } = useI18n();
    const [copied, setCopied] = useState(false);
    const source = textOf(node) || reactText(children);
    const copy = () => {
        const clipboard = navigator.clipboard;
        if (clipboard === undefined) return;
        void clipboard.writeText(source).then(() => {
            setCopied(true);
            setTimeout(() => setCopied(false), 1500);
        }).catch(() => undefined);
    };
    return (
        <div className="poph-msg-md__code">
            <pre>{children}</pre>
            <button
                type="button"
                className="poph-msg-md__copy"
                aria-label={copied ? t("conversation.copiedCode") : t("conversation.copyCode")}
                onClick={copy}
            >
                {copied ? t("conversation.copiedCode") : t("conversation.copyCode")}
            </button>
        </div>
    );
}

function SafeLink({
    href,
    children,
}: {
    href?: string;
    children?: ReactNode;
}) {
    const target = safeLinkTarget(href);
    if (target === null) {
        return <span className="poph-msg-md__text-link">{children}</span>;
    }
    return (
        <a href={target} target="_blank" rel="noopener noreferrer nofollow">
            {children}
        </a>
    );
}

const COMPONENTS: Components = {
    a: ({ href, children }) => <SafeLink href={href}>{children}</SafeLink>,
    pre: ({ children, node }) => (
        <CodeBlock node={node as MarkdownNode | undefined}>{children}</CodeBlock>
    ),
    table: ({ children }) => (
        <div className="poph-msg-md__table">
            <table>{children}</table>
        </div>
    ),
    img: ({ alt, src }) => {
        const target = safeLinkTarget(src);
        if (target === null) {
            return (
                <span className="poph-msg-md__image">
                    {alt === undefined || alt === "" ? "image" : alt}
                </span>
            );
        }
        return (
            <span className="poph-msg-md__image">
                <a href={target} target="_blank" rel="noopener noreferrer nofollow">
                    {alt === undefined || alt === "" ? target : alt}
                </a>
            </span>
        );
    },
};

export type MessageTextProps = {
    text: string;
    dialect?: ChatDialect;
};

export function MessageText({ text, dialect = "markdown" }: MessageTextProps) {
    const source = useMemo(() => prepareMessageSource(text, dialect), [text, dialect]);
    return (
        <div className="poph-msg-md">
            <ReactMarkdown
                remarkPlugins={[[remarkGfm, { singleTilde: false }], remarkBreaks, remarkChatDialect]}
                urlTransform={(url) => url}
                components={COMPONENTS}
            >
                {source}
            </ReactMarkdown>
        </div>
    );
}
