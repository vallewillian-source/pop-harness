import type { ReactNode } from "react";
import { Link } from "react-router-dom";
import {
    IconBuilding,
    IconCheck,
    IconLink,
    IconMessage,
    IconTag,
    IconUsers,
    SofaCard,
} from "@sofacoding/sofa-ui";
import type { HomeActivity } from "../shell/homeData";
import { IconBookOpen } from "../shell/icons";
import { useI18n } from "../../i18n";
import { activityTime, shortDate } from "./homeTime";

export type ActivityPanelProps = {
    orgId: string;
    activities: HomeActivity[];
};

function iconFor(kind: HomeActivity["kind"]): ReactNode {
    switch (kind) {
        case "test":
            return <IconCheck size={13} />;
        case "knowledge":
            return <IconBookOpen size={13} />;
        case "channel":
            return <IconLink size={13} />;
        case "agent":
            return <IconUsers size={13} />;
        case "product":
            return <IconTag size={13} />;
        case "company":
            return <IconBuilding size={13} />;
    }
}

export function ActivityPanel({ orgId, activities }: ActivityPanelProps) {
    const { translate } = useI18n();
    const title = translate("home.activityTitle");
    const all = `/orgs/${encodeURIComponent(orgId)}/agents`;

    function rowTitle(activity: HomeActivity): string {
        switch (activity.kind) {
            case "test":
                return translate("home.activityTestTitle", { date: shortDate(activity.at) });
            case "knowledge":
                return translate("home.activityKnowledgeTitle");
            case "channel":
                return translate("home.activityChannelTitle");
            case "agent":
                return translate("home.activityAgentTitle");
            case "product":
                return translate("home.activityProductTitle");
            case "company":
                return translate("home.activityCompanyTitle");
        }
    }

    function rowContext(activity: HomeActivity): string {
        const agent = activity.agentName ?? "";
        switch (activity.kind) {
            case "test": {
                const count = activity.messageCount ?? 0;
                if (count === 0) return translate("home.activityTestBodyEmpty", { agent });
                if (count === 1) return translate("home.activityTestBodyOne", { agent });
                return translate("home.activityTestBodyMany", { agent, count });
            }
            case "channel":
                return activity.subject ?? agent;
            case "agent":
                return agent === "" ? (activity.subject ?? "") : agent;
            default:
                return activity.subject ?? "";
        }
    }

    if (activities.length === 0) {
        return (
            <SofaCard padding="none" className="poph-hm-activity poph-hm-activity--empty">
                <div className="poph-hm-activity__head">
                    <h2 className="poph-hm-activity__title">{title}</h2>
                </div>
                <div className="poph-hm-activity__empty">
                    <span className="poph-hm-activity__empty-icon">
                        <IconMessage size={20} />
                    </span>
                    <p className="poph-hm-activity__empty-title">
                        {translate("home.activityEmptyTitle")}
                    </p>
                    <p className="poph-hm-activity__empty-body">
                        {translate("home.activityEmptyBody")}
                    </p>
                </div>
            </SofaCard>
        );
    }

    return (
        <SofaCard padding="none" className="poph-hm-activity">
            <div className="poph-hm-activity__head">
                <h2 className="poph-hm-activity__title">{title}</h2>
                <Link className="poph-hm-activity__all" to={all}>
                    {translate("home.activityViewAll")}
                </Link>
            </div>
            <div className="poph-hm-activity__list">
                {activities.map((activity) => (
                    <div className="poph-hm-activity__row" key={activity.id}>
                        <span className="poph-hm-activity__icon">{iconFor(activity.kind)}</span>
                        <span className="poph-hm-activity__text">
                            <span className="poph-hm-activity__line">
                                <span className="poph-hm-activity__row-title">{rowTitle(activity)}</span>
                                <span className="poph-hm-activity__time">{activityTime(activity.at)}</span>
                            </span>
                            <span className="poph-hm-activity__context">{rowContext(activity)}</span>
                        </span>
                    </div>
                ))}
            </div>
        </SofaCard>
    );
}
