import { IconLock, SofaButton, SofaEmptyState, SofaErrorState, SofaSkeleton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { IconInbox } from "../shell/icons";

export function InboxListSkeleton() {
    const { translate: t } = useI18n();
    return (
        <div className="poph-inbox-skeleton" aria-busy="true" aria-label={t("inbox.loadingLabel")}>
            {[0, 1, 2, 3, 4, 5].map((row) => (
                <div className="poph-inbox-skeleton__row" key={row}>
                    <SofaSkeleton width={34} height={34} radius="9px" />
                    <div className="poph-inbox-skeleton__lines">
                        <SofaSkeleton width={220} height={14} />
                        <SofaSkeleton width={380} height={12} />
                        <SofaSkeleton width={120} height={12} />
                    </div>
                    <SofaSkeleton width={32} height={22} radius="4px" />
                </div>
            ))}
        </div>
    );
}

export function InboxEmpty({
    variant,
    onAction,
}: {
    variant: "mine" | "filtered";
    onAction: () => void;
}) {
    const { translate: t } = useI18n();
    const mine = variant === "mine";
    return (
        <SofaEmptyState
            icon={<IconInbox size={22} aria-hidden="true" />}
            title={mine ? t("inbox.emptyTitle") : t("inbox.emptyFilteredTitle")}
            description={mine ? t("inbox.emptyDescription") : t("inbox.emptyFilteredDescription")}
            action={
                <SofaButton variant="primary" size="sm" onClick={onAction}>
                    {mine ? t("inbox.emptyAction") : t("inbox.clearFilters")}
                </SofaButton>
            }
        />
    );
}

export function InboxDenied({ onBack }: { onBack: () => void }) {
    const { translate: t } = useI18n();
    return (
        <SofaEmptyState
            icon={<IconLock size={22} aria-hidden="true" />}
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
    onRetry,
    onBack,
}: {
    onRetry: () => void;
    onBack: () => void;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaErrorState
            title={t("inbox.errorTitle")}
            description={t("inbox.errorDescription")}
            retry={{ label: t("inbox.retry"), onClick: onRetry }}
            action={
                <SofaButton variant="subtle" size="sm" onClick={onBack}>
                    {t("inbox.backHome")}
                </SofaButton>
            }
        />
    );
}
