import { IconFile } from "@sofacoding/sofa-ui";
import type { KnowledgeItem } from "../../api/knowledge";
import {
    IconFileSpreadsheet,
    IconFileText,
    IconGlobe,
    IconImage,
} from "../shell/icons";
import { knowledgeItemKind } from "./libraryData";

export type KnowledgeItemIconProps = {
    item: Pick<KnowledgeItem, "title" | "content">;
    size?: number;
    className?: string;
};

export function KnowledgeItemIcon({
    item,
    size = 16,
    className = "poph-knowledge-kind",
}: KnowledgeItemIconProps) {
    const kind = knowledgeItemKind(item);
    const icon =
        kind === "link" ? (
            <IconGlobe size={size} aria-hidden="true" />
        ) : kind === "image" ? (
            <IconImage size={size} aria-hidden="true" />
        ) : kind === "markdown" ? (
            <IconFileText size={size} aria-hidden="true" />
        ) : kind === "sheet" ? (
            <IconFileSpreadsheet size={size} aria-hidden="true" />
        ) : (
            <IconFile size={size} aria-hidden="true" />
        );
    return (
        <span className={className} data-knowledge-kind={kind} aria-hidden="true">
            {icon}
        </span>
    );
}
