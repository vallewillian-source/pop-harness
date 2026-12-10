import type { ReactNode } from "react";
import {
    IconUsers,
    SofaButton,
    SofaCard,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { ListEmptyState } from "../inbox/ListEmptyState";

export function TeamSkeleton() {
    const { translate: t } = useI18n();

    return (
        <div className="poph-team-skeleton" aria-busy="true" aria-label={t("team.loading")}>
            <SofaSkeleton height={48} radius="10px" />
            <div className="poph-team-skeleton__table">
                <SofaSkeleton height={34} radius="10px" />
                {Array.from({ length: 4 }, (_, index) => (
                    <div key={index} className="poph-team-skeleton__row">
                        <SofaSkeleton width={190} height={16} />
                        <SofaSkeleton width={260} height={16} />
                        <SofaSkeleton width={170} height={16} />
                        <SofaSkeleton width={80} height={16} />
                    </div>
                ))}
            </div>
        </div>
    );
}

export function TeamError({
    onRetry,
    onHome,
}: {
    onRetry: () => void;
    onHome: () => void;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard className="poph-team-state">
            <SofaErrorState
                title={t("team.loadErrorTitle")}
                description={t("team.loadErrorBody")}
                action={
                    <>
                        <SofaButton variant="primary" onClick={onRetry}>
                            {t("team.retry")}
                        </SofaButton>
                        <SofaButton variant="secondary" onClick={onHome}>
                            {t("team.backHome")}
                        </SofaButton>
                    </>
                }
            />
        </SofaCard>
    );
}

export function TeamEmpty({ action }: { action: ReactNode }) {
    const { translate: t } = useI18n();
    return (
        <ListEmptyState
            tone="page"
            icon={<IconUsers size={28} strokeWidth={1.5} aria-hidden="true" />}
            title={t("team.emptyTitle")}
            description={t("team.emptyBody")}
            actions={action}
        />
    );
}

export function TeamFilteredEmpty({ onClear }: { onClear: () => void }) {
    const { translate: t } = useI18n();
    return (
        <ListEmptyState
            tone="result"
            icon={<IconUsers size={20} strokeWidth={1.5} aria-hidden="true" />}
            title={t("team.filteredTitle")}
            description={t("team.filteredBody")}
            action={{ label: t("team.clearFilters"), onClick: onClear }}
        />
    );
}
