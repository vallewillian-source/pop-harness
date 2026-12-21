import { useMemo } from "react";
import { parseBotMarkdown } from "./parse";
import { MarkdownDocument } from "./render";

export type BotMarkdownProps = {
    text: string;
};

export function BotMarkdown({ text }: BotMarkdownProps) {
    const root = useMemo(() => parseBotMarkdown(text), [text]);
    if (text.trim() === "") return null;
    return <MarkdownDocument root={root} variant="bot" />;
}
