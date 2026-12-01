import { SofaCard, SofaSkeleton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";

function AgentSkeleton() {
    return (
        <SofaCard padding="none" className="poph-hm-agent poph-hm-skeleton__agent">
            <div className="poph-hm-skeleton__agent-head">
                <SofaSkeleton width={36} height={36} radius="10px" />
                <div className="poph-hm-skeleton__stack">
                    <SofaSkeleton width={120} height={18} />
                    <SofaSkeleton width={150} height={15} />
                </div>
            </div>
            <SofaSkeleton width={328} height={20} />
            <SofaSkeleton width={220} height={14} />
            <SofaSkeleton width={200} height={28} radius="6px" />
        </SofaCard>
    );
}

export function HomeSkeleton() {
    const { translate } = useI18n();
    return (
        <div className="poph-hm-skeleton" role="status" aria-busy="true">
            <span className="sofa-visually-hidden">{translate("common.loading")}</span>
            <SofaCard padding="none" className="poph-hm-hero poph-hm-skeleton__hero">
                <div className="poph-hm-skeleton__row">
                    <SofaSkeleton width={36} height={36} radius="18px" />
                    <div className="poph-hm-skeleton__stack">
                        <SofaSkeleton width={229} height={22} />
                        <SofaSkeleton width={338} height={18} />
                    </div>
                </div>
                <div className="poph-hm-skeleton__row">
                    <SofaSkeleton width={87} height={22} radius="4px" />
                    <SofaSkeleton width={87} height={32} radius="6px" />
                </div>
            </SofaCard>
            <SofaCard padding="none" className="poph-hm-steps poph-hm-skeleton__steps">
                <div className="poph-hm-skeleton__steps-head">
                    <SofaSkeleton width={117} height={20} />
                    <SofaSkeleton width={171} height={16} />
                </div>
                <div className="poph-hm-skeleton__steps-list">
                    {[0, 1, 2, 3].map((index) => (
                        <div className="poph-hm-skeleton__step" key={index}>
                            <SofaSkeleton width={18} height={18} radius="9px" />
                            <div className="poph-hm-skeleton__stack">
                                <SofaSkeleton width={103} height={16} />
                                <SofaSkeleton width={74} height={15} />
                            </div>
                        </div>
                    ))}
                </div>
            </SofaCard>
            <div className="poph-hm__grid">
                <section className="poph-hm-assistants">
                    <div className="poph-hm-skeleton__section-head">
                        <SofaSkeleton width={117} height={20} />
                    </div>
                    <div className="poph-hm-assistants__grid">
                        <AgentSkeleton />
                        <AgentSkeleton />
                    </div>
                </section>
                <SofaCard padding="none" className="poph-hm-activity poph-hm-skeleton__activity">
                    <div className="poph-hm-skeleton__activity-head">
                        <SofaSkeleton width={111} height={18} />
                        <SofaSkeleton width={44} height={14} />
                    </div>
                    {[0, 1, 2].map((index) => (
                        <div className="poph-hm-skeleton__activity-row" key={index}>
                            <SofaSkeleton width={24} height={24} radius="6px" />
                            <div className="poph-hm-skeleton__stack">
                                <SofaSkeleton width={140} height={14} />
                                <SofaSkeleton width={180} height={13} />
                            </div>
                        </div>
                    ))}
                </SofaCard>
                <section className="poph-hm-help poph-hm-skeleton__help">
                    <SofaSkeleton width={80} height={18} />
                    <div className="poph-hm-help__grid">
                        {[0, 1, 2].map((index) => (
                            <div className="poph-hm-help__card poph-hm-skeleton__help-card" key={index}>
                                <SofaSkeleton width={16} height={16} />
                                <div className="poph-hm-skeleton__stack">
                                    <SofaSkeleton width={150} height={15} />
                                    <SofaSkeleton width={120} height={13} />
                                </div>
                            </div>
                        ))}
                    </div>
                </section>
                <SofaCard padding="none" className="poph-hm-tip poph-hm-skeleton__tip">
                    <SofaSkeleton width={80} height={16} />
                    <SofaSkeleton width={310} height={32} />
                    <SofaSkeleton width={135} height={14} />
                </SofaCard>
            </div>
        </div>
    );
}
