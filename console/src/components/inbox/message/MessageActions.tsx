import { SofaIcon, SofaMenu, type SofaMenuItemSpec } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type MessageActionsSide = "in" | "agent" | "human" | "system";

export type MessageActionsProps = {
    side: MessageActionsSide;
    canReply: boolean;
    canReact: boolean;
    copyText: string;
    onReply?: () => void;
    onReact?: () => void;
};

async function copyToClipboard(value: string): Promise<void> {
    try {
        const clipboard = globalThis.navigator?.clipboard;
        if (clipboard?.writeText !== undefined) {
            await clipboard.writeText(value);
            return;
        }
    } catch {
        return;
    }
    if (typeof document === "undefined" || typeof document.execCommand !== "function") return;
    const area = document.createElement("textarea");
    area.value = value;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    try {
        document.execCommand("copy");
    } catch {
        return;
    } finally {
        area.remove();
    }
}

export function MessageActions({
    side,
    canReply,
    canReact,
    copyText,
    onReply,
    onReact,
}: MessageActionsProps) {
    const { translate: t } = useI18n();
    const copyValue = copyText.trim();
    const items: SofaMenuItemSpec[] = [];
    if (canReply && onReply !== undefined) {
        items.push({
            id: "reply",
            label: t("conversation.reply.action"),
            icon: (
                <SofaIcon size={15} aria-hidden="true">
                    <path d="m9 17-6-6 6-6" />
                    <path d="M3 11h11a7 7 0 0 1 7 7v1" />
                </SofaIcon>
            ),
            onSelect: onReply,
        });
    }
    if (canReact && onReact !== undefined) {
        items.push({
            id: "react",
            label: t("conversation.reactions.trigger"),
            icon: (
                <SofaIcon size={15} aria-hidden="true">
                    <circle cx="12" cy="12" r="9" />
                    <path d="M8.5 14.5a4.5 4.5 0 0 0 7 0M9 9.5v.01M15 9.5v.01" />
                </SofaIcon>
            ),
            onSelect: onReact,
        });
    }
    if (copyValue !== "") {
        items.push({
            id: "copy",
            label: t("conversation.reply.copy"),
            icon: (
                <SofaIcon size={15} aria-hidden="true">
                    <rect x="9" y="9" width="12" height="12" rx="2" />
                    <path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1" />
                </SofaIcon>
            ),
            onSelect: () => {
                void copyToClipboard(copyValue);
            },
        });
    }
    if (items.length === 0) return null;
    const trigger = (
        <button
            type="button"
            className="poph-msg-actions__trigger"
            aria-label={t("conversation.reply.more")}
            title={t("conversation.reply.more")}
        >
            <SofaIcon size={16} aria-hidden="true">
                <path d="m6 9 6 6 6-6" />
            </SofaIcon>
        </button>
    );
    return (
        <SofaMenu
            trigger={trigger}
            items={items}
            label={t("conversation.reply.more")}
            align={side === "in" ? "start" : "end"}
        />
    );
}
