import type { ReactNode } from "react";
import {
    IconAlertCircle,
    IconRefresh,
    IconSearch,
    IconUsers,
    SofaBanner,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaSkeleton,
    SofaSpinner,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import "../../styles/contacts.css";

export type ContactEmptyProps = {
    title: string;
    description?: string;
    action?: ReactNode;
    icon?: ReactNode;
    className?: string;
};

export function ContactEmptyState({ title, description, action, icon, className }: ContactEmptyProps) {
    return (
        <SofaEmptyState
            icon={icon}
            title={title}
            description={description}
            action={action}
            className={["poph-contact-states__empty", className ?? ""].filter(Boolean).join(" ")}
        />
    );
}

export type ContactErrorProps = {
    title?: string;
    description?: string;
    onRetry?: () => void;
    className?: string;
};

export function ContactErrorState({ title, description, onRetry, className }: ContactErrorProps) {
    const { translate: t } = useI18n();
    return (
        <SofaErrorState
            title={title ?? t("contacts.loadError")}
            description={description}
            retry={onRetry === undefined ? undefined : { label: t("contacts.retry"), onClick: onRetry }}
            className={["poph-contact-states__error", className ?? ""].filter(Boolean).join(" ")}
        />
    );
}

export type ContactNotFoundProps = {
    onBack?: () => void;
    className?: string;
};

export function ContactNotFoundState({ onBack, className }: ContactNotFoundProps) {
    const { translate: t } = useI18n();
    return (
        <SofaEmptyState
            icon={<IconAlertCircle size={24} aria-hidden="true" />}
            title={t("contacts.notFoundTitle")}
            description={t("contacts.notFoundDescription")}
            action={
                onBack === undefined ? undefined : (
                    <SofaButton variant="secondary" size="sm" onClick={onBack}>
                        {t("contacts.back")}
                    </SofaButton>
                )
            }
            className={["poph-contact-states__not-found", className ?? ""].filter(Boolean).join(" ")}
        />
    );
}

export type ContactListSkeletonProps = {
    rows?: number;
    className?: string;
};

export function ContactListSkeleton({ rows = 6, className }: ContactListSkeletonProps) {
    const count = Math.max(1, Math.min(20, Math.floor(rows)));
    return (
        <div
            className={["poph-contact-states__skeleton", className ?? ""].filter(Boolean).join(" ")}
            aria-hidden="true"
        >
            {Array.from({ length: count }, (_, index) => (
                <div className="poph-contact-states__skeleton-row" key={index}>
                    <SofaAvatarSkeleton />
                    <div className="poph-contact-states__skeleton-lines">
                        <SofaSkeleton width="58%" height={13} />
                        <SofaSkeleton width="36%" height={11} />
                    </div>
                </div>
            ))}
        </div>
    );
}

function SofaAvatarSkeleton() {
    return (
        <span className="poph-contact-states__skeleton-avatar">
            <SofaSkeleton width={36} height={36} radius="var(--pop-radius-sm, 8px)" />
        </span>
    );
}

export function ContactListLoading({ rows = 6, className }: ContactListSkeletonProps) {
    const { translate: t } = useI18n();
    return (
        <div
            className={["poph-contact-states__loading", className ?? ""].filter(Boolean).join(" ")}
            role="status"
            aria-live="polite"
            aria-busy="true"
        >
            <span className="poph-contact-states__visually-hidden">{t("contacts.loading")}</span>
            <ContactListSkeleton rows={rows} />
        </div>
    );
}

export function ContactSyncingState({ rows = 6 }: ContactListSkeletonProps) {
    const { translate: t } = useI18n();
    return (
        <div className="poph-contact-states__syncing" role="status" aria-live="polite" aria-busy="true">
            <div className="poph-contact-states__syncing-head">
                <p className="poph-contact-states__syncing-label">
                    <SofaSpinner size={16} />
                    <span>{t("contacts.syncing")}</span>
                </p>
                <p className="poph-contact-states__syncing-hint">{t("contacts.syncingHint")}</p>
            </div>
            <ContactListSkeleton rows={rows} />
        </div>
    );
}

export type ContactEmptyOrgProps = {
    className?: string;
};

export function ContactEmptyOrgState({ className }: ContactEmptyOrgProps) {
    const { translate: t } = useI18n();
    return (
        <ContactEmptyState
            icon={<IconUsers size={24} aria-hidden="true" />}
            title={t("contacts.emptyOrgTitle")}
            description={t("contacts.emptyOrg")}
            className={className}
        />
    );
}

export type ContactEmptyChannelProps = {
    synced?: boolean;
    onSync?: () => void;
    syncing?: boolean;
    className?: string;
};

export function ContactEmptyChannelState({ synced, onSync, syncing = false, className }: ContactEmptyChannelProps) {
    const { translate: t } = useI18n();
    return (
        <ContactEmptyState
            icon={<IconUsers size={24} aria-hidden="true" />}
            title={t("contacts.emptyChannelTitle")}
            description={t(synced ? "contacts.emptySyncedChannel" : "contacts.emptyChannel")}
            action={
                onSync === undefined ? undefined : (
                    <SofaButton
                        variant="primary"
                        size="sm"
                        loading={syncing}
                        disabled={syncing}
                        icon={<IconRefresh size={14} aria-hidden="true" />}
                        onClick={onSync}
                    >
                        {t("contacts.syncNow")}
                    </SofaButton>
                )
            }
            className={className}
        />
    );
}

export type ContactNoResultsProps = {
    query: string;
    onClear?: () => void;
    className?: string;
};

export function ContactNoResultsState({ query, onClear, className }: ContactNoResultsProps) {
    const { translate: t } = useI18n();
    return (
        <ContactEmptyState
            icon={<IconSearch size={24} aria-hidden="true" />}
            title={t("contacts.noResultsTitle")}
            description={t("contacts.noResults", { query })}
            action={
                onClear === undefined ? undefined : (
                    <SofaButton variant="primary" size="sm" onClick={onClear}>
                        {t("contacts.clearSearch")}
                    </SofaButton>
                )
            }
            className={className}
        />
    );
}

export type ContactDisconnectedProps = {
    date: string;
    onReconnect?: () => void;
    className?: string;
};

export function ContactChannelDisconnected({ date, onReconnect, className }: ContactDisconnectedProps) {
    const { translate: t } = useI18n();
    return (
        <SofaBanner
            tone="warn"
            className={["poph-contact-states__disconnected", className ?? ""].filter(Boolean).join(" ")}
            action={
                onReconnect === undefined ? undefined : (
                    <SofaButton variant="subtle" size="sm" onClick={onReconnect}>
                        {t("contacts.reconnect")}
                    </SofaButton>
                )
            }
        >
            {t("contacts.disconnected", { date })}
        </SofaBanner>
    );
}

export type ContactManyUnnamedProps = {
    hidden?: number;
    onReconnect?: () => void;
    className?: string;
};

export function ContactManyUnnamedState({ hidden, onReconnect, className }: ContactManyUnnamedProps) {
    const { translate: t } = useI18n();
    return (
        <SofaBanner
            tone="warn"
            title={t("contacts.manyUnnamedTitle")}
            className={["poph-contact-states__unnamed", className ?? ""].filter(Boolean).join(" ")}
            action={
                onReconnect === undefined ? undefined : (
                    <SofaButton variant="subtle" size="sm" onClick={onReconnect}>
                        {t("contacts.reconnect")}
                    </SofaButton>
                )
            }
        >
            <span>{t("contacts.manyUnnamed")}</span>
            {hidden !== undefined && hidden > 0 && (
                <strong> {t(hidden === 1 ? "contacts.hiddenOne" : "contacts.hiddenMany", { count: hidden })}</strong>
            )}
        </SofaBanner>
    );
}

export type ContactOfflineProps = {
    onRetry?: () => void;
    className?: string;
};

export function ContactOfflineState({ onRetry, className }: ContactOfflineProps) {
    const { translate: t } = useI18n();
    return (
        <SofaErrorState
            title={t("contacts.offline")}
            description={t("contacts.offlineHint")}
            retry={onRetry === undefined ? undefined : { label: t("contacts.retry"), onClick: onRetry }}
            className={["poph-contact-states__offline", className ?? ""].filter(Boolean).join(" ")}
        />
    );
}

export function ContactDetailsBodySkeleton() {
    return (
        <div className="poph-contact-details-skeleton" data-testid="contact-details-skeleton">
            <SofaSkeleton width={84} height={11} />
            <SofaSkeleton lines={3} height={14} />
            <SofaSkeleton width={72} height={11} />
            <SofaSkeleton lines={2} height={14} />
            <SofaSkeleton width={96} height={11} />
            <SofaSkeleton lines={2} height={14} />
            <SofaSkeleton width={132} height={12} />
        </div>
    );
}

export function ContactDetailsSkeleton() {
    return (
        <div className="poph-contact-details poph-contact-details--loading" aria-busy="true">
            <div className="poph-contact-details__top poph-contact-details__top--skeleton">
                <div className="poph-contact-details__identity">
                    <SofaSkeleton width={72} height={72} radius="var(--poph-radius-avatar, 10px)" />
                    <div className="poph-contact-details__titles">
                        <SofaSkeleton width={168} height={18} />
                        <SofaSkeleton width={132} height={12} />
                    </div>
                    <SofaSkeleton width={130} height={32} radius="var(--pop-radius-md, 10px)" />
                </div>
            </div>
            <div className="poph-contact-details__body">
                <ContactDetailsBodySkeleton />
            </div>
        </div>
    );
}
