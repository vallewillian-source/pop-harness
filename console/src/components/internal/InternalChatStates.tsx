import {
    IconLock,
    IconMessage,
    IconPlus,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

export function InternalListSkeleton() {
    const { translate: t } = useI18n();
    return (
        <div className="poph-internal-skeleton" aria-busy="true" aria-label={t("internal.loadingLabel")}>
            {[0, 1, 2, 3, 4].map((row) => (
                <div className="poph-internal-skeleton__row" key={row}>
                    <SofaSkeleton width={36} height={36} radius="9px" />
                    <div className="poph-internal-skeleton__lines">
                        <SofaSkeleton width={180} height={14} />
                        <SofaSkeleton width={280} height={12} />
                    </div>
                    <SofaSkeleton width={28} height={18} radius="4px" />
                </div>
            ))}
        </div>
    );
}

export function InternalEmpty({
    canWrite,
    filtered,
    onCreate,
    onClear,
}: {
    canWrite: boolean;
    filtered: boolean;
    onCreate: () => void;
    onClear: () => void;
}) {
    const { translate: t } = useI18n();
    if (filtered) {
        return (
            <SofaEmptyState
                icon={<IconMessage size={22} aria-hidden="true" />}
                title={t("inbox.emptyFilteredTitle")}
                description={t("inbox.emptyFilteredDescription")}
                action={
                    <SofaButton variant="secondary" size="sm" onClick={onClear}>
                        {t("inbox.clearFilters")}
                    </SofaButton>
                }
            />
        );
    }
    return (
        <SofaEmptyState
            icon={<IconMessage size={22} aria-hidden="true" />}
            title={t("internal.emptyTitle")}
            description={t("internal.emptyDescription")}
            action={
                canWrite ? (
                    <SofaButton
                        variant="primary"
                        size="sm"
                        icon={<IconPlus size={14} aria-hidden="true" />}
                        onClick={onCreate}
                    >
                        {t("internal.newConversation")}
                    </SofaButton>
                ) : undefined
            }
        />
    );
}

export function InternalError({ onRetry }: { onRetry: () => void }) {
    const { translate: t } = useI18n();
    return (
        <SofaErrorState
            title={t("internal.errorTitle")}
            description={t("internal.errorDescription")}
            retry={{ label: t("internal.retry"), onClick: onRetry }}
        />
    );
}

export function InternalDenied({ onBack }: { onBack: () => void }) {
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

export function InternalUnavailable({ onBack }: { onBack: () => void }) {
    const { translate: t } = useI18n();
    return (
        <SofaEmptyState
            icon={<IconMessage size={22} aria-hidden="true" />}
            title={t("internal.notFoundTitle")}
            description={t("internal.notFoundDescription")}
            action={
                <SofaButton variant="secondary" size="sm" onClick={onBack}>
                    {t("internal.notFoundAction")}
                </SofaButton>
            }
        />
    );
}
