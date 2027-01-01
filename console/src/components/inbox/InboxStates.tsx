import {
    IconSearch,
    IconUser,
    SofaBanner,
    SofaButton,
    SofaErrorState,
    SofaPermissionDenied,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { OrgEventsStatus } from "../../hooks/useOrgEvents";
import { useDelayedVisible } from "../../hooks/useDelayedVisible";
import { useI18n } from "../../i18n";
import { IconInbox, IconMessagesSquare } from "../shell/icons";
import { ListEmptyState } from "./ListEmptyState";

export const CONSOLE_MODE_STORAGE_KEY = "poph-console.mode";

function advancedMode(): boolean {
    try {
        return globalThis.localStorage?.getItem(CONSOLE_MODE_STORAGE_KEY) === "advanced";
    } catch {
        return false;
    }
}

export function errorDetail(error: unknown): string | undefined {
    if (error === null || error === undefined) return undefined;
    if (error instanceof ApiError) {
        return [error.code, `HTTP ${error.status}`, error.message].join(" · ");
    }
    if (error instanceof Error) return error.message;
    return String(error);
}

export function InboxListSkeleton() {
    const { translate: t } = useI18n();
    const visible = useDelayedVisible();
    if (!visible) return null;
    return (
        <div className="poph-inbox-skeleton" aria-busy="true" aria-label={t("inbox.loadingLabel")}>
            {[0, 1, 2, 3, 4, 5].map((row) => (
                <div className="poph-inbox-skeleton__row" key={row}>
                    <SofaSkeleton width={36} height={36} radius="9px" />
                    <div className="poph-inbox-skeleton__lines">
                        <SofaSkeleton width={220} height={14} />
                        <SofaSkeleton width={380} height={12} />
                        <SofaSkeleton width={90} height={12} />
                    </div>
                    <SofaSkeleton width={32} height={22} radius="4px" />
                </div>
            ))}
        </div>
    );
}

export function ConversationSkeleton() {
    const { translate: t } = useI18n();
    return (
        <div
            className="poph-conv-skeleton"
            aria-busy="true"
            aria-label={t("conversation.loadingHistory")}
        >
            <div className="poph-conv-skeleton__header">
                <SofaSkeleton width={36} height={36} radius="9px" />
                <div className="poph-conv-skeleton__header-lines">
                    <SofaSkeleton width={240} height={14} />
                    <SofaSkeleton width={150} height={12} />
                </div>
            </div>
            {[0, 1, 2, 3].map((block) => (
                <div
                    className={`poph-conv-skeleton__block poph-conv-skeleton__block--${
                        block % 2 === 0 ? "left" : "right"
                    }`}
                    key={block}
                >
                    <SofaSkeleton
                        width={block % 2 === 0 ? "68%" : "54%"}
                        height={block === 0 ? 56 : 64}
                        radius="12px"
                    />
                </div>
            ))}
        </div>
    );
}

export function InboxFeedBanner({
    status,
    onReconnect,
}: {
    status: OrgEventsStatus;
    onReconnect: () => void;
}) {
    const { translate: t } = useI18n();
    if (status !== "retrying" && status !== "failed") return null;
    return (
        <SofaBanner
            className="poph-inbox-feed"
            tone="warn"
            action={
                <SofaButton variant="subtle" size="sm" onClick={onReconnect}>
                    {t("inbox.feedReconnectNow")}
                </SofaButton>
            }
        >
            {t("inbox.feedReconnecting")}
        </SofaBanner>
    );
}

export function InboxWelcome({ onSeeChannels }: { onSeeChannels?: () => void }) {
    const { translate: t } = useI18n();
    return (
        <ListEmptyState
            tone="welcome"
            icon={<IconInbox size={26} strokeWidth={1.5} />}
            title={t("inbox.welcomeTitle")}
            description={t("inbox.welcomeDescription")}
            action={
                onSeeChannels !== undefined
                    ? { label: t("inbox.welcomeAction"), onClick: onSeeChannels }
                    : undefined
            }
            hintsTitle={t("inbox.welcomeHintsTitle")}
            hintsLabel={t("common.moreInfo")}
            hints={[
                {
                    term: t("inbox.welcomeHintAiTerm"),
                    description: t("inbox.welcomeHintAiDescription"),
                },
                {
                    term: t("inbox.welcomeHintQueueTerm"),
                    description: t("inbox.welcomeHintQueueDescription"),
                },
                {
                    term: t("inbox.welcomeHintHumanTerm"),
                    description: t("inbox.welcomeHintHumanDescription"),
                },
            ]}
        />
    );
}

export function InboxMineEmpty({ onSeeQueue }: { onSeeQueue: () => void }) {
    const { translate: t } = useI18n();
    return (
        <ListEmptyState
            tone="result"
            icon={<IconUser size={20} strokeWidth={1.5} />}
            title={t("inbox.emptyTitle")}
            description={t("inbox.emptyDescription")}
            action={{ label: t("inbox.emptyAction"), onClick: onSeeQueue }}
        />
    );
}

export function InternalWelcome({
    onStart,
    onStartGroup,
}: {
    onStart?: () => void;
    onStartGroup?: () => void;
}) {
    const { translate: t } = useI18n();
    return (
        <ListEmptyState
            tone="welcome"
            icon={<IconMessagesSquare size={26} strokeWidth={1.5} />}
            title={t("internal.emptyTitle")}
            description={t("internal.emptyDescription")}
            action={
                onStart !== undefined
                    ? { label: t("internal.newConversation"), onClick: onStart }
                    : undefined
            }
            secondaryAction={
                onStartGroup !== undefined
                    ? { label: t("internal.newGroup"), onClick: onStartGroup }
                    : undefined
            }
            hintsTitle={t("internal.emptyHintsTitle")}
            hintsLabel={t("common.moreInfo")}
            hints={[
                {
                    term: t("internal.tabDirect"),
                    description: t("internal.emptyHintDirectDescription"),
                },
                {
                    term: t("internal.tabGroups"),
                    description: t("internal.emptyHintGroupDescription"),
                },
            ]}
        />
    );
}

export function ListNoResults({
    title,
    description,
    clearLabel,
    onClear,
}: {
    title: string;
    description: string;
    clearLabel: string;
    onClear: () => void;
}) {
    return (
        <ListEmptyState
            tone="result"
            icon={<IconSearch size={20} strokeWidth={1.5} />}
            title={title}
            description={description}
            action={{ label: clearLabel, onClick: onClear }}
        />
    );
}

export function InboxDenied({ onBack }: { onBack: () => void }) {
    const { translate: t } = useI18n();
    return (
        <SofaPermissionDenied
            title={t("inbox.deniedTitle")}
            description={t("inbox.deniedDescription")}
            action={
                <SofaButton variant="secondary" size="sm" onClick={onBack}>
                    {t("inbox.deniedAction")}
                </SofaButton>
            }
        />
    );
}

export function InboxError({
    error,
    onRetry,
    onBack,
}: {
    error?: unknown;
    onRetry: () => void;
    onBack: () => void;
}) {
    const { translate: t } = useI18n();
    const detail = advancedMode() ? errorDetail(error) : undefined;
    return (
        <SofaErrorState
            title={t("inbox.errorTitle")}
            description={t("inbox.errorDescription")}
            details={detail}
            retry={{ label: t("inbox.retry"), onClick: onRetry }}
            action={
                <SofaButton variant="subtle" size="sm" onClick={onBack}>
                    {t("inbox.backHome")}
                </SofaButton>
            }
        />
    );
}
