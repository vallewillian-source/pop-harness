import { SofaBanner } from "@sofacoding/sofa-ui";
import { useCapabilities } from "../api/capabilities";
import { useI18n } from "../i18n";

export type SearchNotReadyBannerProps =
    | { orgId: string; ready?: undefined; className?: string }
    | { orgId?: undefined; ready: boolean | null; className?: string };

export function SearchNotReadyBanner({ orgId, ready, className }: SearchNotReadyBannerProps) {
    const { translate: t } = useI18n();
    const { capabilities, loading } = useCapabilities(orgId ?? null);
    const searchReady =
        ready !== undefined
            ? ready
            : loading
              ? null
              : (capabilities?.search.ready ?? null);
    if (searchReady !== false) return null;
    return (
        <SofaBanner tone="warn" className={className} title={t("common.searchNotReadyTitle")}>
            {t("common.searchNotReadyBody")}
        </SofaBanner>
    );
}
