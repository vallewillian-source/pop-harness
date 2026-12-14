import { useMemo, useRef, useState, type KeyboardEvent } from "react";
import { SofaAvatar, SofaModal } from "@sofacoding/sofa-ui";
import type { ReactionActor, ReactionGroup } from "../../../api/conversation";
import { useI18n } from "../../../i18n";
import { reactionTotal } from "../conversationData";
import { reactionActorName } from "./useReactions";

export type ReactionSheetProps = {
    open: boolean;
    groups: ReactionGroup[];
    canReact: boolean;
    onOpenChange: (open: boolean) => void;
    onRemoveOwn: () => void;
};

type Row = {
    emoji: string;
    reactor: ReactionActor;
    own: boolean;
};

export function ReactionSheet({ open, groups, canReact, onOpenChange, onRemoveOwn }: ReactionSheetProps) {
    const { translate: t } = useI18n();
    const [tab, setTab] = useState<string>("all");
    const tabsRef = useRef<HTMLDivElement | null>(null);
    const bodyRef = useRef<HTMLDivElement | null>(null);

    const labels = useMemo(
        () => ({
            you: t("conversation.reactions.you"),
            youBy: (operator: string) => t("conversation.reactions.youBy", { operator }),
            participant: (n: number) => t("conversation.reactions.participant", { number: n }),
        }),
        [t],
    );

    const activeTab = tab === "all" || groups.some((group) => group.emoji === tab) ? tab : "all";
    const rows: Row[] = useMemo(() => {
        const collected: Row[] = [];
        for (const group of groups) {
            if (activeTab !== "all" && group.emoji !== activeTab) continue;
            for (const reactor of group.reactors) {
                collected.push({ emoji: group.emoji, reactor, own: reactor.kind === "account" });
            }
        }
        return collected;
    }, [activeTab, groups]);

    const total = reactionTotal(groups);

    const onTabsKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
        const tabs = [
            "all",
            ...groups.map((group) => group.emoji),
        ];
        const index = tabs.indexOf(activeTab);
        let next: number | null = null;
        if (event.key === "ArrowRight") next = Math.min(index + 1, tabs.length - 1);
        else if (event.key === "ArrowLeft") next = Math.max(index - 1, 0);
        else if (event.key === "Home") next = 0;
        else if (event.key === "End") next = tabs.length - 1;
        if (next === null) return;
        event.preventDefault();
        const value = tabs[next];
        if (value !== undefined) setTab(value);
        tabsRef.current
            ?.querySelectorAll<HTMLButtonElement>('[role="tab"]')
            [next]?.focus();
    };

    const onBodyKeyDown = (event: KeyboardEvent<HTMLDivElement>) => {
        if (event.key !== "ArrowDown" && event.key !== "ArrowUp") return;
        const focusables = Array.from(
            bodyRef.current?.querySelectorAll<HTMLButtonElement>(
                ".poph-reaction-sheet__remove",
            ) ?? [],
        );
        if (focusables.length === 0) return;
        event.preventDefault();
        const current = focusables.indexOf(document.activeElement as HTMLButtonElement);
        const delta = event.key === "ArrowDown" ? 1 : -1;
        const next = focusables[Math.max(0, Math.min(current + delta, focusables.length - 1))];
        next?.focus();
    };

    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={t("conversation.reactions.sheetTitle")}
            description={t("conversation.reactions.sheetCount", { count: total })}
            closeLabel={t("conversation.reactions.closeSheet")}
            size="sm"
            className="poph-reaction-sheet"
        >
            <div className="poph-reaction-sheet__body" ref={bodyRef} onKeyDown={onBodyKeyDown}>
                <div
                    ref={tabsRef}
                    className="poph-reaction-sheet__tabs"
                    role="tablist"
                    aria-label={t("conversation.reactions.sheetTitle")}
                    onKeyDown={onTabsKeyDown}
                >
                    <button
                        type="button"
                        role="tab"
                        aria-selected={activeTab === "all"}
                        aria-label={t("conversation.reactions.tabAll")}
                        tabIndex={activeTab === "all" ? 0 : -1}
                        className={
                            activeTab === "all"
                                ? "poph-reaction-sheet__tab poph-reaction-sheet__tab--active"
                                : "poph-reaction-sheet__tab"
                        }
                        onClick={() => setTab("all")}
                    >
                        {t("conversation.reactions.tabAll")} {total}
                    </button>
                    {groups.map((group) => (
                        <button
                            key={group.emoji}
                            type="button"
                            role="tab"
                            aria-selected={activeTab === group.emoji}
                            aria-label={t("conversation.reactions.tabEmoji", {
                                emoji: group.emoji,
                            })}
                            tabIndex={activeTab === group.emoji ? 0 : -1}
                            className={
                                activeTab === group.emoji
                                    ? "poph-reaction-sheet__tab poph-reaction-sheet__tab--active"
                                    : "poph-reaction-sheet__tab"
                            }
                            onClick={() => setTab(group.emoji)}
                        >
                            {group.emoji} {group.count}
                        </button>
                    ))}
                </div>

                {rows.length === 0 ? (
                    <p className="poph-reaction-sheet__empty">
                        {t("conversation.reactions.emptyTab")}
                    </p>
                ) : (
                    <ul className="poph-reaction-sheet__rows" role="list">
                        {rows.map((row, index) => {
                            const name = reactionActorName(row.reactor, labels);
                            const avatarName =
                                row.reactor.kind === "account" &&
                                (row.reactor.operator_name?.trim() ?? "") !== ""
                                    ? (row.reactor.operator_name as string)
                                    : name;
                            return (
                                <li
                                    key={`${row.emoji}-${row.reactor.kind}-${index}`}
                                    className="poph-reaction-sheet__row"
                                    data-own={row.own || undefined}
                                >
                                    <SofaAvatar
                                        name={avatarName}
                                        size={36}
                                        identity={
                                            row.reactor.kind === "participant" ||
                                            row.reactor.kind === "contact"
                                                ? "clients"
                                                : "members"
                                        }
                                    />
                                    <span className="poph-reaction-sheet__emoji" aria-hidden="true">
                                        {row.emoji}
                                    </span>
                                    <span className="poph-reaction-sheet__who">
                                        <span className="poph-reaction-sheet__name">{name}</span>
                                        {row.own && (
                                            <span className="poph-reaction-sheet__hint">
                                                {canReact
                                                    ? t("conversation.reactions.removeOwnHint")
                                                    : t("conversation.reactions.readOnlyHint")}
                                            </span>
                                        )}
                                    </span>
                                    {row.own && canReact && (
                                        <button
                                            type="button"
                                            className="poph-reaction-sheet__remove"
                                            aria-label={t("conversation.reactions.remove")}
                                            title={t("conversation.reactions.remove")}
                                            onClick={() => {
                                                onRemoveOwn();
                                                onOpenChange(false);
                                            }}
                                        >
                                            ×
                                        </button>
                                    )}
                                </li>
                            );
                        })}
                    </ul>
                )}

                {!canReact && (
                    <p className="poph-reaction-sheet__readonly" role="note">
                        {t("conversation.reactions.readOnlyBody")}
                    </p>
                )}
            </div>
        </SofaModal>
    );
}
