import { useMemo } from "react";
import { Link, useNavigate, useParams } from "react-router-dom";
import { IconArrowRight, IconCalendar, SofaCountChip, SofaErrorState } from "@sofacoding/sofa-ui";
import { useI18n } from "../i18n";
import type { TranslationKey } from "../i18n/catalog";
import type { TranslationParams } from "../i18n/types";
import type { TestConversation } from "../api/testChat";
import {
    homeActivities,
    homeReadiness,
    integrationOwnerKind,
    useHomeData,
    type HomeData,
    type HomeReadiness,
    type HomeStepId,
} from "../components/shell/homeData";
import { usePeople } from "../hooks/usePeople";
import { useSession } from "../session/Session";
import { personNameFallback } from "../api/people";
import { HeroStatus, type HeroTone } from "../components/home/HeroStatus";
import {
    HomeOperation,
    useHomeOperation,
} from "../components/home/HomeOperation";
import { useHeroDismissed } from "../components/home/useHeroDismissed";
import { NextSteps, type HomeStep } from "../components/home/NextSteps";
import { ConnectModelCard } from "../components/setup/ConnectModelCard";
import { FirstRunChoices } from "../components/setup/FirstRunChoices";
import { modelConfigured } from "../api/instanceModel";
import { useInstanceModel } from "../components/setup/useInstanceModel";
import { AssistantCard } from "../components/home/AssistantCard";
import { assistantHealth, type AssistantHealth } from "../components/home/assistantHealth";
import { AssistantAddCard, AssistantEmpty } from "../components/home/AssistantEmpty";
import { ActivityPanel } from "../components/home/ActivityPanel";
import { QuickHelp } from "../components/home/QuickHelp";
import { TipCard } from "../components/home/TipCard";
import { HomeSkeleton } from "../components/home/HomeSkeleton";
import { pageDateParts, shortAgo } from "../components/home/homeTime";
import "../styles/home.css";

type Translate = (key: TranslationKey, params?: TranslationParams) => string;

function latestTest(tests: TestConversation[] | undefined): TestConversation | null {
    if (tests === undefined || tests.length === 0) return null;
    return (
        [...tests].sort(
            (a, b) => (b.last_message_at ?? b.updated_at) - (a.last_message_at ?? a.updated_at),
        )[0] ?? null
    );
}

function whatsappConnectedAt(data: HomeData): number | null {
    for (const agent of data.agents) {
        const connected = data.integrations.some(
            (item) =>
                item.agent_id === agent.id &&
                item.kind === "whatsapp" &&
                item.status === "active" &&
                item.connection_state === "connected",
        );
        if (connected) return agent.updated_at;
    }
    const assistantLess = data.integrations.some(
        (item) =>
            (item.agent_id === null || item.agent_id === undefined) &&
            item.kind === "whatsapp" &&
            item.status === "active" &&
            item.connection_state === "connected",
    );
    return assistantLess ? data.org.updated_at : null;
}

function activeChannelNames(data: HomeData, translate: Translate): string[] {
    const kinds = new Set<string>();
    for (const item of data.integrations) {
        if (item.status === "active" && item.connection_state === "connected") {
            kinds.add(item.kind);
        }
    }
    const names: string[] = [];
    if (kinds.has("whatsapp")) names.push(translate("home.channelWhatsapp"));
    if (["site", "website", "web", "chat"].some((kind) => kinds.has(kind))) {
        names.push(translate("home.channelSite"));
    }
    return names;
}

function stepLabel(step: HomeStepId, translate: Translate): string {
    switch (step) {
        case "company":
            return translate("home.stepCompany");
        case "assistant":
            return translate("home.stepAssistant");
        case "knowledge":
            return translate("home.stepKnowledge");
        case "channel":
            return translate("home.stepChannel");
        case "test":
            return translate("home.stepTest");
    }
}

function buildSteps(
    data: HomeData,
    readiness: HomeReadiness,
    orgId: string,
    translate: Translate,
    canWrite: boolean,
): HomeStep[] {
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    const first = data.agents[0];
    const test = first === undefined ? null : latestTest(data.tests[first.id]);
    const channelAt = whatsappConnectedAt(data);
    const testTo =
        first === undefined
            ? `${base}/agents`
            : `${base}/agents/${encodeURIComponent(first.id)}/test-chat`;
    const testMeta = readiness.latestTestFailed
        ? translate("home.factAiError")
        : readiness.done.test && test !== null
          ? translate("home.assistantLastTested", {
                when: shortAgo(test.last_message_at ?? test.updated_at),
            })
          : first === undefined
            ? translate("home.stepTestMetaGeneric")
            : translate("home.stepTestMeta", { name: first.name.split(" ")[0] ?? first.name });

    return [
        {
            id: "company",
            title: translate(readiness.done.company ? "home.stepCompanyDone" : "home.stepCompany"),
            meta: data.org.name,
            action: readiness.done.company ? undefined : translate("home.stepActionCreate"),
            to: `${base}/empresa`,
            done: readiness.done.company,
        },
        {
            id: "assistant",
            title: translate(
                readiness.done.assistant ? "home.stepAssistantDone" : "home.stepAssistant",
            ),
            meta: first?.name,
            action: readiness.done.assistant ? undefined : translate("home.emptyAssistantsAction"),
            to: canWrite ? `${base}/agents/new` : `${base}/agents`,
            done: readiness.done.assistant,
        },
        {
            id: "knowledge",
            title: translate(
                readiness.done.knowledge ? "home.stepKnowledgeDone" : "home.stepKnowledge",
            ),
            meta: data.groups[0]?.name,
            action: readiness.done.knowledge
                ? undefined
                : translate("home.stepKnowledgeAction"),
            to: `${base}/knowledge`,
            done: readiness.done.knowledge,
        },
        {
            id: "channel",
            title: translate(readiness.done.channel ? "home.stepChannelDone" : "home.stepChannel"),
            meta: channelAt === null ? undefined : shortAgo(channelAt),
            action: readiness.done.channel ? undefined : translate("home.stepChannelPending"),
            to: `${base}/channels`,
            done: readiness.done.channel,
        },
        {
            id: "test",
            title: translate("home.stepTestTitle"),
            meta: testMeta,
            action: readiness.latestTestFailed
                ? translate("home.stepTestFix")
                : translate("home.stepTestAction"),
            to: testTo,
            done: readiness.done.test,
        },
    ];
}

export function Home() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate, locale } = useI18n();
    const { data, loading, error, reload } = useHomeData(orgId);
    const { canWrite, session, reloadOrgs } = useSession();
    const instanceModel = useInstanceModel(session?.scope === "global");
    const { people } = usePeople(orgId);
    const operation = useHomeOperation(orgId);
    const memberName = useMemo(() => {
        const names = new Map<string, string>();
        for (const person of people) {
            const trimmed = person.name.trim();
            if (trimmed !== "" && !names.has(person.actorId)) {
                names.set(person.actorId, trimmed);
            }
        }
        return (actorId: string) => names.get(actorId) ?? personNameFallback(actorId);
    }, [people]);
    const readiness = useMemo(() => homeReadiness(data), [data]);
    const healths = useMemo(() => {
        const entries = new Map<string, AssistantHealth>();
        if (data !== null) {
            for (const agent of data.agents) {
                entries.set(
                    agent.id,
                    assistantHealth(
                        agent,
                        data.integrations.filter((item) => item.agent_id === agent.id),
                        data.tests[agent.id],
                    ),
                );
            }
        }
        return entries;
    }, [data]);
    const orderedAgents = useMemo(() => {
        if (data === null) return [];
        return data.agents
            .map((agent, index) => ({
                agent,
                index,
                rank: healths.get(agent.id)?.rank ?? Number.MAX_SAFE_INTEGER,
            }))
            .sort((a, b) => a.rank - b.rank || a.index - b.index)
            .map((entry) => entry.agent);
    }, [data, healths]);
    const activities = useMemo(() => {
        if (data === null) return [];
        const hasAssistantLess = data.integrations.some(
            (item) =>
                item.agent_id === null ||
                item.agent_id === undefined ||
                integrationOwnerKind(item) === "member",
        );
        if (data.agents.length === 0 && !hasAssistantLess) return [];
        return homeActivities(data, translate, memberName);
    }, [data, translate, locale, memberName]);
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    const modelReady = instanceModel.status === "ready" && instanceModel.model !== null;
    const showConnectModel = modelReady && !modelConfigured(instanceModel.model);
    const showFirstRunChoices =
        modelReady && modelConfigured(instanceModel.model) && data !== null && data.agents.length === 0;
    const date = pageDateParts(new Date());
    const { dismissed, dismiss } = useHeroDismissed(orgId);

    const empty = data === null || data.agents.length === 0;
    const success =
        !empty &&
        readiness.pending.length === 0 &&
        readiness.testDone &&
        !readiness.latestTestFailed;
    const heroVisible = !(success && dismissed);
    const tone: HeroTone = success ? "success" : empty ? "empty" : "attention";

    const channelNames = data === null ? [] : activeChannelNames(data, translate);
    const channelsFact =
        channelNames.length === 0
            ? translate("home.factWhatsappOff")
            : channelNames.length === 1 && channelNames[0] === translate("home.channelWhatsapp")
              ? translate("home.factWhatsappOn")
              : translate("home.factChannelsActive", {
                    channels: channelNames.join(translate("home.factConnector")),
                });
    const facts = [
        readiness.latestTestFailed
            ? translate("home.factAiError")
            : readiness.aiConnected
              ? translate("home.factAiOn")
              : translate("home.factAiOff"),
        channelsFact,
        readiness.activeAgents === 0
            ? translate("home.factAgentsNone")
            : readiness.activeAgents === 1
              ? translate("home.factAgentsOne")
              : translate("home.factAgentsMany", { count: readiness.activeAgents }),
    ].join(" · ");

    const pendingStep = readiness.pending[0];
    const attentionCount =
        readiness.pending.length +
        (readiness.latestTestFailed && readiness.done.test ? 1 : 0);

    const heroTitle = success
        ? translate("home.heroLiveTitle")
        : empty
          ? translate("home.heroEmptyTitle")
          : attentionCount === 1
            ? translate("home.heroAttentionTitleOne")
            : translate("home.heroAttentionTitleMany", { count: attentionCount });
    const heroBody = success
        ? facts
        : empty
          ? translate("home.heroEmptyBody")
          : readiness.latestTestFailed
            ? translate("home.heroAttentionFixBody")
            : translate("home.heroAttentionBody", {
                  step: pendingStep === undefined ? "" : stepLabel(pendingStep, translate),
              });
    const heroTag = success
        ? translate("home.heroTagOk")
        : empty
          ? translate("home.heroTagEmpty")
          : translate("home.heroTagAttention");
    const firstAgent = data === null ? undefined : data.agents[0];
    const testChatTo =
        firstAgent === undefined
            ? `${base}/agents`
            : `${base}/agents/${encodeURIComponent(firstAgent.id)}/test-chat`;
    const heroAction = success
        ? translate("home.heroActionLive")
        : empty
          ? translate("home.heroEmptyAction")
          : readiness.latestTestFailed
            ? translate("home.stepTestFix")
            : pendingStep === "channel"
              ? translate("home.stepChannelPending")
              : pendingStep === "knowledge"
                ? translate("home.stepKnowledgeAction")
                : pendingStep === "company"
                  ? translate("home.stepActionCreate")
                  : translate("home.stepTestAction");
    const heroTo = success
        ? `${base}/inbox`
        : empty
          ? canWrite
              ? `${base}/agents/new`
              : `${base}/agents`
          : readiness.latestTestFailed
            ? testChatTo
            : pendingStep === "channel"
              ? `${base}/channels`
              : pendingStep === "knowledge"
                ? `${base}/knowledge`
                : pendingStep === "company"
                  ? `${base}/empresa`
                  : testChatTo;

    const steps = useMemo(() => {
        if (data === null) return [];
        return buildSteps(data, readiness, orgId, translate, canWrite);
    }, [data, readiness, translate, locale, orgId, canWrite]);

    const showError = error !== null && data === null;
    const showSkeleton = loading && data === null && !showError;

    return (
        <div className="poph-hm">
            <header className="poph-hm__header">
                <h1 className="poph-hm__title">{translate("home.pageTitle")}</h1>
                <div className="poph-hm__support">
                    <p className="poph-hm__description">{translate("home.pageDescription")}</p>
                    <span className="poph-hm__date">
                        <IconCalendar size={13} aria-hidden="true" />
                        <span className="poph-hm__date-weekday">{date.weekday}</span>
                        <span className="poph-hm__date-sep" aria-hidden="true">·</span>
                        <span className="poph-hm__date-day">{date.day}</span>
                    </span>
                </div>
            </header>

            {showError ? (
                <div className="poph-hm__error">
                    <SofaErrorState
                        title={translate("home.loadError")}
                        retry={{ label: translate("home.loadErrorRetry"), onClick: reload }}
                    />
                </div>
            ) : showSkeleton || data === null ? (
                <HomeSkeleton />
            ) : (
                <div className="poph-hm__content">
                    {showConnectModel && instanceModel.model !== null && (
                        <ConnectModelCard
                            model={instanceModel.model}
                            onApplied={(updated) => {
                                instanceModel.setModel(updated);
                                reload();
                            }}
                        />
                    )}
                    {showFirstRunChoices && (
                        <FirstRunChoices
                            onStartFromScratch={() =>
                                navigate(canWrite ? `${base}/agents/new` : `${base}/agents`)
                            }
                            onExampleCreated={() => reloadOrgs()}
                        />
                    )}
                    {heroVisible && (
                        <HeroStatus
                            tone={tone}
                            title={heroTitle}
                            body={heroBody}
                            tag={heroTag}
                            action={heroAction}
                            onAction={() => navigate(heroTo)}
                            onDismiss={success ? dismiss : undefined}
                            dismissLabel={translate("home.heroDismiss")}
                        />
                    )}
                    {success ? (
                        <HomeOperation orgId={orgId} operation={operation} />
                    ) : (
                        <NextSteps steps={steps} />
                    )}
                    <div className="poph-hm__grid">
                        <section className="poph-hm-assistants" aria-labelledby="poph-hm-assistants-title">
                            <div className="poph-hm-section-head">
                                <div className="poph-hm-section-head__titles">
                                    <h2
                                        className="poph-hm-section-head__title"
                                        id="poph-hm-assistants-title"
                                    >
                                        {translate("home.assistantsTitle")}
                                    </h2>
                                    {data.agents.length > 0 && (
                                        <SofaCountChip>{data.agents.length}</SofaCountChip>
                                    )}
                                </div>
                                {data.agents.length > 0 && (
                                    <Link
                                        className="poph-hm-section-head__link"
                                        to={`${base}/agents`}
                                    >
                                        {translate("home.assistantsViewAll")}
                                        <IconArrowRight size={11} />
                                    </Link>
                                )}
                            </div>
                            {data.agents.length === 0 ? (
                                <div className="poph-hm-assistants__grid">
                                    <AssistantEmpty orgId={orgId} canWrite={canWrite} />
                                </div>
                            ) : (
                                <div className="poph-hm-assistants__grid">
                                    {(tone === "attention"
                                        ? orderedAgents.slice(0, 1)
                                        : orderedAgents.slice(0, 2)
                                    ).map((agent) => {
                                        const health = healths.get(agent.id);
                                        if (health === undefined) return null;
                                        const liveCount =
                                            health.kind !== "live" || operation.data === null
                                                ? null
                                                : (operation.data.ai.by_agent.find(
                                                      (item) => item.agent_id === agent.id,
                                                  )?.count ?? 0);
                                        return (
                                            <AssistantCard
                                                key={agent.id}
                                                orgId={orgId}
                                                agent={agent}
                                                health={health}
                                                liveCount={liveCount}
                                                liveLoading={operation.loading}
                                            />
                                        );
                                    })}
                                    {(tone === "attention" || data.agents.length === 1) && (
                                        <AssistantAddCard orgId={orgId} />
                                    )}
                                </div>
                            )}
                        </section>
                        <ActivityPanel orgId={orgId} activities={activities} />
                        <QuickHelp orgId={orgId} live={success} />
                        <TipCard orgId={orgId} />
                    </div>
                </div>
            )}
        </div>
    );
}
