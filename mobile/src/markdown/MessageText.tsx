import { useMemo } from "react";
import { parseChatMarkdown, type ChatDialect } from "./parse";
import { MarkdownDocument } from "./render";

export type MessageTextProps = {
    text: string;
    dialect?: ChatDialect;
};

export function MessageText({ text, dialect = "markdown" }: MessageTextProps) {
    const root = useMemo(() => parseChatMarkdown(text, dialect), [text, dialect]);
    return <MarkdownDocument root={root} variant="chat" />;
}
