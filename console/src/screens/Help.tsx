import type { ReactNode } from "react";
import { useNavigate, useParams } from "react-router-dom";
import { IconChevronRight, IconMessage, SofaButton, SofaCard } from "@sofacoding/sofa-ui";
import { useAffordance } from "../assistant";
import { useConsoleMode } from "../components/shell/mode";
import { shellRoute } from "../components/shell/nav";
import {
    IconBookOpen,
    IconBotOutline,
    IconInbox,
    IconLayoutGrid,
    IconMessagesSquare,
} from "../components/shell/icons";
import { useI18n } from "../i18n";
import type { TranslationKey } from "../i18n/catalog";
import { PageHeader } from "../ui/PageHeader";
import { useUiConfig } from "../ui/UiConfigProvider";
import "../styles/help.css";

const GLOSSARY: readonly { term: TranslationKey; body: TranslationKey }[] = [
    { term: "helpCenter.glossaryCompanyTerm", body: "helpCenter.glossaryCompanyBody" },
    { term: "helpCenter.glossaryAssistantTerm", body: "helpCenter.glossaryAssistantBody" },
    { term: "helpCenter.glossaryChannelTerm", body: "helpCenter.glossaryChannelBody" },
    { term: "helpCenter.glossaryKnowledgeTerm", body: "helpCenter.glossaryKnowledgeBody" },
    { term: "helpCenter.glossaryDepartmentTerm", body: "helpCenter.glossaryDepartmentBody" },
    { term: "helpCenter.glossaryTestTerm", body: "helpCenter.glossaryTestBody" },
];

const GLOSSARY_ANCHOR = "poph-glossary";

export function Help() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { advanced } = useConsoleMode();
    const { translate: t } = useI18n();
    const ui = useUiConfig();
    const base = `/orgs/${encodeURIComponent(orgId)}`;
    const helpText = ui.help.text.trim() === "" ? t("helpCenter.supportAction") : ui.help.text;

    const topics: { icon: ReactNode; title: TranslationKey; body: TranslationKey; route: string }[] = [
        {
            icon: <IconBotOutline size={18} />,
            title: "helpCenter.topicAssistantsTitle",
            body: "helpCenter.topicAssistantsBody",
            route: shellRoute("assistants", orgId),
        },
        {
            icon: <IconBookOpen size={18} />,
            title: "helpCenter.topicKnowledgeTitle",
            body: "helpCenter.topicKnowledgeBody",
            route: shellRoute("knowledge", orgId),
        },
        {
            icon: <IconMessage size={18} />,
            title: "helpCenter.topicChannelsTitle",
            body: "helpCenter.topicChannelsBody",
            route: shellRoute("channels", orgId),
        },
        {
            icon: <IconLayoutGrid size={18} />,
            title: "helpCenter.topicCatalogTitle",
            body: "helpCenter.topicCatalogBody",
            route: shellRoute("catalog", orgId),
        },
        {
            icon: <IconInbox size={18} />,
            title: "helpCenter.topicInboxTitle",
            body: "helpCenter.topicInboxBody",
            route: shellRoute("inbox", orgId),
        },
        {
            icon: <IconMessagesSquare size={18} />,
            title: "helpCenter.topicTeamTitle",
            body: "helpCenter.topicTeamBody",
            route: shellRoute("departments", orgId),
        },
    ];

    const steps: { title: TranslationKey; body: TranslationKey; route: string }[] = [
        {
            title: "helpCenter.stepCreateTitle",
            body: "helpCenter.stepCreateBody",
            route: `${base}/agents/new`,
        },
        {
            title: "helpCenter.stepTeachTitle",
            body: "helpCenter.stepTeachBody",
            route: shellRoute("knowledge", orgId),
        },
        {
            title: "helpCenter.stepConnectTitle",
            body: "helpCenter.stepConnectBody",
            route: `${base}/channels/whatsapp/connect`,
        },
        {
            title: "helpCenter.stepTestTitle",
            body: "helpCenter.stepTestBody",
            route: shellRoute("assistants", orgId),
        },
    ];

    const companyLinks: { label: TranslationKey; route: string }[] = [
        { label: "company.tabData", route: `${base}/empresa/dados` },
        { label: "company.tabAi", route: `${base}/empresa/ia` },
        { label: "company.tabAccess", route: `${base}/empresa/acesso` },
        { label: "company.tabBackup", route: `${base}/empresa/backup` },
    ];

    const shortcuts: { label: TranslationKey; keys: string[] }[] = [
        { label: "helpCenter.shortcutSearch", keys: [t("shell.searchShortcut")] },
        { label: "helpCenter.shortcutNav", keys: ["Tab", "Shift+Tab"] },
        {
            label: "helpCenter.shortcutActivate",
            keys: ["Enter", t("shell.shortcutSpaceKey")],
        },
        { label: "helpCenter.shortcutClose", keys: ["Esc"] },
        { label: "helpCenter.shortcutHelp", keys: ["?"] },
    ];

    const scrollToGlossary = () => {
        document.getElementById(GLOSSARY_ANCHOR)?.scrollIntoView({ block: "start" });
    };

    const openSearch = () => {
        const field = document.querySelector<HTMLInputElement>(".poph-gsearch__field");
        field?.focus();
        field?.select();
    };

    useAffordance({
        id: "help.topic",
        kind: "list",
        label: t("helpCenter.glossaryTitle"),
        items: GLOSSARY.map((entry) => t(entry.term)),
        total: GLOSSARY.length,
    });

    useAffordance({
        id: "help.search",
        kind: "button",
        label: t("helpCenter.shortcutSearch"),
        onClick: openSearch,
    });

    useAffordance({
        id: "help.agents",
        kind: "button",
        label: t("home.helpTeachTitle"),
        onClick: () => navigate(`${base}/agents`),
    });

    useAffordance({
        id: "help.channels",
        kind: "button",
        label: t("home.helpWhatsappTitle"),
        onClick: () => navigate(`${base}/channels`),
    });

    useAffordance({
        id: "help.glossary",
        kind: "button",
        label: t("home.helpGlossaryTitle"),
        onClick: scrollToGlossary,
    });

    useAffordance({
        id: "help.support",
        kind: "button",
        label: ui.help.url === "" ? t("helpCenter.supportAction") : helpText,
        visible: advanced,
        onClick: () => {
            if (ui.help.url === "") {
                navigate(shellRoute("diagnostics", orgId));
            } else {
                window.open(ui.help.url, "_blank", "noopener,noreferrer");
            }
        },
    });

    return (
        <div className="poph-help">
            <PageHeader title={t("shell.navHelp")} />

            <div className="poph-help__body">
                <p className="poph-help__intro">{t("helpCenter.introBody")}</p>

                <section className="poph-help__section" aria-labelledby="poph-help-topics-title">
                    <div className="poph-help__section-head">
                        <h2 className="poph-help__section-title" id="poph-help-topics-title">
                            {t("helpCenter.topicsTitle")}
                        </h2>
                    </div>
                    <div className="poph-help__topics">
                        {topics.map((topic) => (
                            <SofaCard
                                key={topic.route}
                                interactive
                                padding="none"
                                className="poph-help__topic"
                                onClick={() => navigate(topic.route)}
                            >
                                <span className="poph-help__topic-inner">
                                    <span className="poph-help__topic-icon">{topic.icon}</span>
                                    <span className="poph-help__topic-text">
                                        <span className="poph-help__topic-title">{t(topic.title)}</span>
                                        <span className="poph-help__topic-body">{t(topic.body)}</span>
                                    </span>
                                    <span className="poph-help__topic-chevron">
                                        <IconChevronRight size={11} />
                                    </span>
                                </span>
                            </SofaCard>
                        ))}
                    </div>
                </section>

                <section className="poph-help__section" aria-labelledby="poph-help-steps-title">
                    <div className="poph-help__section-head">
                        <h2 className="poph-help__section-title" id="poph-help-steps-title">
                            {t("helpCenter.stepsTitle")}
                        </h2>
                    </div>
                    <ol className="poph-help__steps">
                        {steps.map((step, index) => (
                            <li key={step.title} className="poph-help__step-item">
                                <SofaCard
                                    interactive
                                    padding="none"
                                    className="poph-help__step"
                                    onClick={() => navigate(step.route)}
                                >
                                    <span className="poph-help__step-inner">
                                        <span className="poph-help__step-seal" aria-hidden="true">
                                            {String(index + 1).padStart(2, "0")}
                                        </span>
                                        <span className="poph-help__step-text">
                                            <span className="poph-help__step-title">{t(step.title)}</span>
                                            <span className="poph-help__step-body">{t(step.body)}</span>
                                        </span>
                                        <span className="poph-help__topic-chevron">
                                            <IconChevronRight size={11} />
                                        </span>
                                    </span>
                                </SofaCard>
                            </li>
                        ))}
                    </ol>
                </section>

                <section className="poph-help__section" aria-labelledby="poph-help-company-title">
                    <div className="poph-help__section-head">
                        <h2 className="poph-help__section-title" id="poph-help-company-title">
                            {t("helpCenter.companySectionTitle")}
                        </h2>
                    </div>
                    <SofaCard padding="md" className="poph-help__company-card">
                        <p className="poph-help__company-body">{t("helpCenter.companySectionBody")}</p>
                        <ul className="poph-help__company-links">
                            {companyLinks.map((link) => (
                                <li key={link.route}>
                                    <button
                                        type="button"
                                        className="poph-help__company-link"
                                        onClick={() => navigate(link.route)}
                                    >
                                        <span>{t(link.label)}</span>
                                        <span className="poph-help__topic-chevron">
                                            <IconChevronRight size={11} />
                                        </span>
                                    </button>
                                </li>
                            ))}
                        </ul>
                    </SofaCard>
                </section>

                <section
                    className="poph-help__section"
                    id={GLOSSARY_ANCHOR}
                    aria-labelledby="poph-help-glossary-title"
                >
                    <div className="poph-help__section-head">
                        <h2 className="poph-help__section-title" id="poph-help-glossary-title">
                            {t("helpCenter.glossaryTitle")}
                        </h2>
                    </div>
                    <div className="poph-help__glossary-grid">
                        {GLOSSARY.map((entry) => (
                            <SofaCard key={entry.term} padding="md" className="poph-help__term-card">
                                <h3 className="poph-help__term-title">{t(entry.term)}</h3>
                                <p className="poph-help__term-body">{t(entry.body)}</p>
                            </SofaCard>
                        ))}
                    </div>
                </section>

                <div
                    className={
                        advanced ? "poph-help__split" : "poph-help__split poph-help__split--single"
                    }
                >
                    <SofaCard padding="md">
                        <h2 className="poph-help__card-heading">{t("helpCenter.shortcutsTitle")}</h2>
                        <ul className="poph-help__shortcuts">
                            {shortcuts.map((entry) => (
                                <li className="poph-help__shortcut-line" key={entry.label}>
                                    <span className="poph-help__shortcut-label">{t(entry.label)}</span>
                                    <span className="poph-help__keys">
                                        {entry.keys.map((key) => (
                                            <kbd className="poph-help__key" key={key}>
                                                {key}
                                            </kbd>
                                        ))}
                                    </span>
                                </li>
                            ))}
                        </ul>
                    </SofaCard>

                    {advanced && (
                        <SofaCard padding="md">
                            <div className="poph-help__support-inner">
                                <h2 className="poph-help__card-heading">{t("helpCenter.supportTitle")}</h2>
                                <p className="poph-help__support-body">{t("helpCenter.supportBody")}</p>
                                {ui.help.url === "" ? (
                                    <SofaButton
                                        variant="secondary"
                                        className="poph-help__button"
                                        onClick={() => navigate(shellRoute("diagnostics", orgId))}
                                    >
                                        {t("helpCenter.supportAction")}
                                    </SofaButton>
                                ) : (
                                    <a
                                        className="poph-help__button poph-help__button--link"
                                        href={ui.help.url}
                                        target="_blank"
                                        rel="noopener noreferrer"
                                    >
                                        {helpText}
                                    </a>
                                )}
                            </div>
                        </SofaCard>
                    )}
                </div>
            </div>
        </div>
    );
}

