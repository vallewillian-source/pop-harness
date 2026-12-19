import type { ReactNode } from "react";
import { useNavigate } from "react-router-dom";
import {
    IconBuilding,
    IconChevronRight,
    IconLink,
    IconMessage,
    IconTag,
    IconUser,
    IconUsers,
    SofaAvatar,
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
            return <IconMessage size={14} />;
        case "knowledge":
            return <IconBookOpen size={14} />;
        case "channel":
            return <IconLink size={14} />;
        case "agent":
            return <IconUsers size={14} />;
        case "product":
            return <IconTag size={14} />;
        case "company":
            return <IconBuilding size={14} />;
        case "conversation":
            return <IconUser size={14} />;
    }
}

export function ActivityPanel({ orgId, activities }: ActivityPanelProps) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    const title = translate("home.activityTitle");
    const base = `/orgs/${encodeURIComponent(orgId)}`;

    function destination(activity: HomeActivity): string {
        switch (activity.kind) {
            case "test":
                return activity.agentId === undefined
                    ? `${base}/agents`
                    : `${base}/agents/${encodeURIComponent(activity.agentId)}/test-chat`;
            case "knowledge":
                return `${base}/knowledge`;
            case "channel":
                return `${base}/channels`;
            case "agent":
                return activity.agentId === undefined
                    ? `${base}/agents`
                    : `${base}/agents/${encodeURIComponent(activity.agentId)}/instructions`;
            case "product":
                return `${base}/products`;
            case "company":
                return `${base}/empresa`;
            case "conversation":
                return activity.conversationId === undefined
                    ? `${base}/inbox`
                    : `${base}/inbox/${encodeURIComponent(activity.conversationId)}`;
        }
    }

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
            case "conversation":
                return activity.departmentName === undefined ||
                    activity.departmentName.trim() === ""
                    ? translate("home.activityConversationTransferredNoDepartment")
                    : translate("home.activityConversationTransferred", {
                          department: activity.departmentName,
                      });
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
                if (activity.agentId === undefined) {
                    return [activity.subject, agent]
                        .filter((part) => part !== undefined && part !== "")
                        .join(" · ");
                }
                return activity.subject ?? agent;
            case "agent":
                return agent === "" ? (activity.subject ?? "") : agent;
            case "conversation":
                return [activity.clientName, activity.agentName]
                    .filter((part) => part !== undefined && part !== "")
                    .join(" · ");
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
                        <IconMessage size={19} />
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
            </div>
            <div className="poph-hm-activity__list">
                {activities.map((activity) => (
                    <button
                        type="button"
                        className="poph-hm-activity__row"
                        key={activity.id}
                        onClick={() => navigate(destination(activity))}
                    >
                        <span
                            className={`poph-hm-activity__icon${
                                activity.memberActorId !== undefined
                                    ? " poph-hm-activity__icon--member"
                                    : ""
                            }`}
                        >
                            {activity.memberActorId !== undefined &&
                            activity.agentName !== undefined &&
                            activity.agentName !== "" ? (
                                <SofaAvatar
                                    name={activity.agentName}
                                    size={24}
                                    identity="members"
                                />
                            ) : (
                                iconFor(activity.kind)
                            )}
                        </span>
                        <span className="poph-hm-activity__text">
                            <span className="poph-hm-activity__row-title">
                                {rowTitle(activity)}
                            </span>
                            <span className="poph-hm-activity__context">
                                {rowContext(activity)}
                            </span>
                        </span>
                        <span className="poph-hm-activity__right">
                            <span className="poph-hm-activity__time">
                                {activityTime(activity.at)}
                            </span>
                            <IconChevronRight size={12} />
                        </span>
                    </button>
                ))}
            </div>
        </SofaCard>
    );
}
