import { useNavigate, useParams } from "react-router-dom";
import { IconChevronRight, IconMessage, SofaButton, SofaCard } from "@sofacoding/sofa-ui";
import { useAffordance } from "../assistant";
import { useConsoleMode } from "../components/shell/mode";
import { shellRoute } from "../components/shell/nav";
import { IconBookOpen, IconCircleHelp } from "../components/shell/icons";
import { useI18n } from "../i18n";
import type { TranslationKey } from "../i18n/catalog";
import { PageHeader } from "../ui/PageHeader";
import { useUiConfig } from "../ui/UiConfigProvider";
import "../styles/interim.css";

const GLOSSARY: readonly { term: TranslationKey; body: TranslationKey }[] = [
    { term: "helpCenter.glossaryCompanyTerm", body: "helpCenter.glossaryCompanyBody" },
    { term: "helpCenter.glossaryAssistantTerm", body: "helpCenter.glossaryAssistantBody" },
    { term: "helpCenter.glossaryChannelTerm", body: "helpCenter.glossaryChannelBody" },
    { term: "helpCenter.glossaryKnowledgeTerm", body: "helpCenter.glossaryKnowledgeBody" },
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
        <div className="poph-interim">
            <PageHeader title={t("shell.navHelp")} />

            <div className="poph-interim__body">
                <div className="poph-interim__strip">
                    <SofaCard
                        interactive
                        padding="none"
                        className="poph-interim__shortcut"
                        onClick={() => navigate(`${base}/agents`)}
                    >
                        <span className="poph-interim__shortcut-inner">
                            <span className="poph-interim__shortcut-icon">
                                <IconBookOpen size={16} />
                            </span>
                            <span className="poph-interim__shortcut-text">
                                <span className="poph-interim__shortcut-title">
                                    {t("home.helpTeachTitle")}
                                </span>
                                <span className="poph-interim__shortcut-body">
                                    {t("home.helpTeachBody")}
                                </span>
                            </span>
                            <span className="poph-interim__shortcut-chevron">
                                <IconChevronRight size={11} />
                            </span>
                        </span>
                    </SofaCard>
                    <SofaCard
                        interactive
                        padding="none"
                        className="poph-interim__shortcut"
                        onClick={() => navigate(`${base}/channels`)}
                    >
                        <span className="poph-interim__shortcut-inner">
                            <span className="poph-interim__shortcut-icon">
                                <IconMessage size={16} />
                            </span>
                            <span className="poph-interim__shortcut-text">
                                <span className="poph-interim__shortcut-title">
                                    {t("home.helpWhatsappTitle")}
                                </span>
                                <span className="poph-interim__shortcut-body">
                                    {t("home.helpWhatsappBody")}
                                </span>
                            </span>
                            <span className="poph-interim__shortcut-chevron">
                                <IconChevronRight size={11} />
                            </span>
                        </span>
                    </SofaCard>
                    <SofaCard
                        interactive
                        padding="none"
                        className="poph-interim__shortcut"
                        onClick={scrollToGlossary}
                    >
                        <span className="poph-interim__shortcut-inner">
                            <span className="poph-interim__shortcut-icon">
                                <IconCircleHelp size={16} />
                            </span>
                            <span className="poph-interim__shortcut-text">
                                <span className="poph-interim__shortcut-title">
                                    {t("home.helpGlossaryTitle")}
                                </span>
                                <span className="poph-interim__shortcut-body">
                                    {t("home.helpGlossaryBody")}
                                </span>
                            </span>
                            <span className="poph-interim__shortcut-chevron">
                                <IconChevronRight size={11} />
                            </span>
                        </span>
                    </SofaCard>
                </div>

                <section className="poph-interim__section" id={GLOSSARY_ANCHOR}>
                    <div className="poph-interim__section-head">
                        <h2 className="poph-interim__section-title">{t("helpCenter.glossaryTitle")}</h2>
                    </div>
                    <div className="poph-interim__grid poph-interim__grid--three">
                        {GLOSSARY.map((entry) => (
                            <SofaCard key={entry.term} padding="md">
                                <h3 className="poph-interim__term-title">{t(entry.term)}</h3>
                                <p className="poph-interim__term-body">{t(entry.body)}</p>
                            </SofaCard>
                        ))}
                    </div>
                </section>

                <div
                    className={
                        advanced
                            ? "poph-interim__split"
                            : "poph-interim__split poph-interim__split--single"
                    }
                >
                    <SofaCard padding="md">
                        <h2 className="poph-interim__card-heading">{t("helpCenter.shortcutsTitle")}</h2>
                        <ul className="poph-interim__shortcuts">
                            {shortcuts.map((entry) => (
                                <li className="poph-interim__shortcut-line" key={entry.label}>
                                    <span className="poph-interim__shortcut-label">{t(entry.label)}</span>
                                    <span className="poph-interim__keys">
                                        {entry.keys.map((key) => (
                                            <kbd className="poph-interim__key" key={key}>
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
                            <div className="poph-interim__support-inner">
                                <h2 className="poph-interim__card-heading">{t("helpCenter.supportTitle")}</h2>
                                <p className="poph-interim__support-body">{t("helpCenter.supportBody")}</p>
                                {ui.help.url === "" ? (
                                    <SofaButton
                                        variant="secondary"
                                        className="poph-interim__button"
                                        onClick={() => navigate(shellRoute("diagnostics", orgId))}
                                    >
                                        {t("helpCenter.supportAction")}
                                    </SofaButton>
                                ) : (
                                    <a
                                        className="poph-interim__button poph-interim__button--link"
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
