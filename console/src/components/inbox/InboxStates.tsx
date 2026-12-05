import {
    IconMessage,
    SofaBanner,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaPermissionDenied,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { OrgEventsStatus } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { IconInbox } from "../shell/icons";

export const CONSOLE_MODE_STORAGE_KEY = "poph-console.mode";

export type InboxEmptyVariant = "mine" | "filtered" | "internal";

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

export function InboxEmpty({
    variant,
    onAction,
}: {
    variant: InboxEmptyVariant;
    onAction?: () => void;
}) {
    const { translate: t } = useI18n();
    const mine = variant === "mine";
    const internal = variant === "internal";
    const title = internal
        ? t("internal.emptyTitle")
        : mine
          ? t("inbox.emptyTitle")
          : t("inbox.emptyFilteredTitle");
    const description = internal
        ? t("internal.emptyDescription")
        : mine
          ? t("inbox.emptyDescription")
          : t("inbox.emptyFilteredDescription");
    const actionLabel = internal
        ? t("internal.newConversation")
        : mine
          ? t("inbox.emptyAction")
          : t("inbox.clearFilters");
    return (
        <SofaEmptyState
            icon={internal ? <IconMessage size={22} aria-hidden="true" /> : <IconInbox size={22} aria-hidden="true" />}
            title={title}
            description={description}
            action={
                onAction !== undefined && actionLabel !== undefined ? (
                    <SofaButton
                        variant={internal || mine ? "primary" : "secondary"}
                        size="sm"
                        onClick={onAction}
                    >
                        {actionLabel}
                    </SofaButton>
                ) : undefined
            }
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
