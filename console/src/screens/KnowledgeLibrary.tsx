import { Link, useNavigate, useParams } from "react-router-dom";
import {
    IconArrowRight,
    SofaButton,
    SofaCard,
    SofaCountChip,
    SofaEmptyState,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { useHomeData } from "../components/shell/homeData";
import { IconBookOpen } from "../components/shell/icons";
import type { KnowledgeGroup } from "../api/knowledge";
import { useI18n } from "../i18n";
import type { I18n, Locale } from "../i18n/types";
import "../styles/interim.css";

const MINUTE = 60_000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const MONTH = 30 * DAY;

type Translator = I18n["translate"];

function relativeTime(at: number, locale: Locale, t: Translator, now: number): string {
    const delta = at - now;
    const size = Math.abs(delta);
    if (size < MINUTE) return t("home.agoNow");
    const format = new Intl.RelativeTimeFormat(locale, { numeric: "auto" });
    if (size >= MONTH) return format.format(Math.round(delta / MONTH), "month");
    if (size >= DAY) return format.format(Math.round(delta / DAY), "day");
    if (size >= HOUR) return format.format(Math.round(delta / HOUR), "hour");
    return format.format(Math.round(delta / MINUTE), "minute");
}

function errorText(error: unknown): string | undefined {
    return error instanceof Error && error.message ? error.message : undefined;
}

export function KnowledgeLibrary() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { locale, translate: t } = useI18n();
    const { data, loading, error, reload } = useHomeData(orgId);
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    const groups: KnowledgeGroup[] = data?.groups ?? [];
    const now = Date.now();

    const agentsLabel = (group: KnowledgeGroup): string => {
        const count = group.agents?.length ?? 0;
        if (count === 0) return t("library.groupAgentsNone");
        if (count === 1) return t("library.groupAgentsOne");
        return t("library.groupAgents", { count });
    };

    const body = (() => {
        if (loading && data === null) {
            return (
                <div className="poph-interim__grid" role="status" aria-busy="true">
                    <span className="sofa-visually-hidden">{t("common.loading")}</span>
                    <SofaSkeleton height={132} radius="14px" />
                    <SofaSkeleton height={132} radius="14px" />
                </div>
            );
        }
        if (error !== null && data === null) {
            return (
                <SofaErrorState
                    title={t("library.loadError")}
                    details={errorText(error)}
                    retry={{ label: t("library.retry"), onClick: reload }}
                />
            );
        }
        if (groups.length === 0) {
            return (
                <SofaCard padding="md">
                    <SofaEmptyState
                        icon={<IconBookOpen size={18} />}
                        title={t("library.emptyTitle")}
                        description={t("library.emptyBody")}
                        action={
                            <SofaButton variant="primary" onClick={() => navigate(`${base}/agents`)}>
                                {t("library.emptyAction")}
                            </SofaButton>
                        }
                    />
                </SofaCard>
            );
        }
        return (
            <div className="poph-interim__grid">
                {groups.map((group) => {
                    const firstAgent = group.agents?.[0];
                    return (
                        <SofaCard key={group.id} padding="md">
                            <div className="poph-interim__group-inner">
                                <h3 className="poph-interim__card-title">{group.name}</h3>
                                {group.description !== "" && (
                                    <p className="poph-interim__card-body">{group.description}</p>
                                )}
                                <p className="poph-interim__meta">
                                    <span>{agentsLabel(group)}</span>
                                    <span className="poph-interim__meta-sep" aria-hidden="true">
                                        ·
                                    </span>
                                    <span>
                                        {t("library.groupUpdated", {
                                            when: relativeTime(group.updated_at, locale, t, now),
                                        })}
                                    </span>
                                </p>
                                {firstAgent !== undefined && (
                                    <Link
                                        className="poph-interim__link"
                                        to={`${base}/agents/${encodeURIComponent(firstAgent)}/knowledge-base`}
                                    >
                                        {t("library.openAgent")}
                                        <IconArrowRight size={11} aria-hidden="true" />
                                    </Link>
                                )}
                            </div>
                        </SofaCard>
                    );
                })}
            </div>
        );
    })();

    return (
        <div className="poph-interim">
            <header className="poph-interim__header">
                <div className="poph-interim__heading">
                    <h1 className="poph-interim__title">{t("library.pageTitle")}</h1>
                    <p className="poph-interim__description">{t("library.pageDescription")}</p>
                </div>
            </header>

            <section className="poph-interim__section">
                <div className="poph-interim__section-head">
                    <h2 className="poph-interim__section-title">{t("library.groupsTitle")}</h2>
                    {groups.length > 0 && (
                        <SofaCountChip className="poph-interim__count">{groups.length}</SofaCountChip>
                    )}
                </div>
                {body}
            </section>
        </div>
    );
}
