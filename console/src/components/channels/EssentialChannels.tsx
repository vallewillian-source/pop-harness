import {
    IconArrowRight,
    IconBot,
    IconExternalLink,
    IconLink,
    IconPhone,
    IconPlay,
    IconPlus,
    IconRefresh,
    SofaButton,
    SofaCard,
    SofaStatusIndicator,
    SofaTag,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { useNavigate } from "react-router-dom";
import type { ReactNode } from "react";
import type { MatrixState } from "../../api/matrix";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import { IconGlobe } from "../shell/icons";
import type { I18n } from "../../i18n/types";
import type { SiteConnection, WhatsappConnection } from "./channelData";
import { relativeMoment } from "./channelData";

type Translator = I18n["translate"];

function stateTone(state: string): SofaStatusTone {
    switch (state) {
        case "connected":
            return "success";
        case "awaiting_scan":
        case "connecting":
            return "attention";
        case "disconnected":
            return "danger";
        default:
            return "muted";
    }
}

function stateLabel(state: string, t: Translator): string {
    switch (state) {
        case "connected":
            return t("channels.statusConnected");
        case "disconnected":
            return t("channels.statusDisconnected");
        case "awaiting_scan":
            return t("channels.statusAwaitingScan");
        case "connecting":
            return t("channels.statusConnecting");
        default:
            return state;
    }
}

export function siteHref(url: string): string {
    return /^https?:\/\//i.test(url) ? url : `https://${url}`;
}

export function snippetFor(url: string, slug: string): string {
    const host = url.replace(/^https?:\/\//i, "").replace(/\/$/, "");
    return `<script src="https://${host}/widget.js"\n  data-assistant="${slug}" async></script>`;
}

export async function copyText(text: string): Promise<boolean> {
    if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) return false;
    try {
        await navigator.clipboard.writeText(text);
        return true;
    } catch {
        return false;
    }
}

function agentKnowledgePath(orgId: string, agentId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}/knowledge-base`;
}

export type EssentialChannelsProps = {
    orgId: string;
    whatsappChannels: WhatsappConnection[];
    site: SiteConnection;
    matrix: MatrixState | null;
    onManageWhatsapp: (connection: WhatsappConnection) => void;
    onReconnect: (connection: WhatsappConnection) => void;
    onAddNumber: () => void;
    onOpenSite: (site: SiteConnection) => void;
    onCopySite: (site: SiteConnection) => void;
    onOpenElement: () => void;
};

export function EssentialChannels({
    orgId,
    whatsappChannels,
    site,
    matrix,
    onManageWhatsapp,
    onReconnect,
    onAddNumber,
    onOpenSite,
    onCopySite,
    onOpenElement,
}: EssentialChannelsProps) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const connected = whatsappChannels.filter((item) => item.connected);
    const attention = whatsappChannels.filter((item) => !item.connected);
    const siteAgent = site !== null ? site.agent : null;
    const siteEnabled = site !== null && site.url !== "";
    const elementOn = matrix?.enabled === true;
    const elementConnected = matrix?.connected === true;

    return (
        <>
            <div className="poph-ch-cards">
                <SofaCard padding="lg" className="poph-ch-card">
                    <div className="poph-ch-card__top">
                        <span
                            className={`poph-ch-card__icon ${
                                attention.length > 0 && connected.length === 0
                                    ? "poph-ch-card__icon--danger"
                                    : "poph-ch-card__icon--whatsapp"
                            }`}
                        >
                            <IconPhone size={20} aria-hidden="true" />
                        </span>
                        <div className="poph-ch-card__titlebox">
                            <h2 className="poph-ch-card__title">WhatsApp</h2>
                            {whatsappChannels.length > 1 ? (
                                <SofaStatusIndicator tone="success">
                                    {t("channels.countMany", { count: whatsappChannels.length })}
                                </SofaStatusIndicator>
                            ) : (
                                <SofaStatusIndicator
                                    tone={
                                        whatsappChannels[0] === undefined
                                            ? "muted"
                                            : stateTone(whatsappChannels[0].state)
                                    }
                                >
                                    {whatsappChannels[0] === undefined
                                        ? t("channels.statusDisconnected")
                                        : stateLabel(whatsappChannels[0].state, t)}
                                </SofaStatusIndicator>
                            )}
                        </div>
                    </div>

                    {whatsappChannels.length === 0 && (
                        <div className="poph-ch-card__panel poph-ch-card__panel--empty">
                            <p className="poph-ch-card__empty-title">
                                {t("channels.emptyWhatsappTitle")}
                            </p>
                            <p className="poph-ch-card__empty-body">
                                {t("channels.emptyWhatsappBody")}
                            </p>
                        </div>
                    )}

                    {whatsappChannels.length === 1 && whatsappChannels[0] !== undefined && (
                        <WhatsappDetails
                            connection={whatsappChannels[0]}
                            onOpenAgent={() => {
                                const agent = whatsappChannels[0]?.agent;
                                if (agent === null || agent === undefined) return;
                                navigate(agentKnowledgePath(orgId, agent.id));
                            }}
                        />
                    )}

                    {whatsappChannels.length > 1 && (
                        <div className="poph-ch-card__connections">
                            {whatsappChannels.map((connection) => (
                                <div
                                    key={connection.integration.id}
                                    className="poph-ch-card__connection"
                                >
                                    <div className="poph-ch-card__connection-info">
                                        <span className="poph-ch-card__connection-phone">
                                            {formatPhone(connection.phone) ||
                                                t("whatsapp.noPhone")}
                                        </span>
                                        <SofaStatusIndicator tone={stateTone(connection.state)}>
                                            {stateLabel(connection.state, t)}
                                        </SofaStatusIndicator>
                                        {connection.department !== null && (
                                            <span className="poph-ch-card__hint">
                                                {t("channels.departmentLabel", {
                                                    department: connection.department.name,
                                                })}
                                            </span>
                                        )}
                                    </div>
                                    <SofaTag tier="default">
                                        {connection.agent?.name ?? t("channels.noAssistant")}
                                    </SofaTag>
                                </div>
                            ))}
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                className="poph-ch-card__add-number"
                                icon={<IconPlus size={14} aria-hidden="true" />}
                                onClick={onAddNumber}
                            >
                                {t("channels.addOtherNumber")}
                            </SofaButton>
                        </div>
                    )}

                    {whatsappChannels.length === 1 && whatsappChannels[0] !== undefined && (
                        <p className="poph-ch-card__hint">
                            {whatsappChannels[0].connected
                                ? t("channels.whatsappHint")
                                : t("channels.reconnectHint")}
                        </p>
                    )}
                    {whatsappChannels.length === 1 && whatsappChannels[0] !== undefined && (
                        <div className="poph-ch-card__actions">
                            {whatsappChannels[0].connected ? (
                                <>
                                    <SofaButton
                                        variant="secondary"
                                        size="sm"
                                        onClick={() => onManageWhatsapp(whatsappChannels[0]!)}
                                    >
                                        {t("channels.manage")}
                                    </SofaButton>
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        className="poph-ch-mobile-hide"
                                        icon={<IconPlus size={14} aria-hidden="true" />}
                                        onClick={onAddNumber}
                                    >
                                        {t("channels.addOtherNumber")}
                                    </SofaButton>
                                </>
                            ) : (
                                <>
                                    <SofaButton
                                        variant="primary"
                                        size="sm"
                                        icon={<IconRefresh size={14} aria-hidden="true" />}
                                        onClick={() => onReconnect(whatsappChannels[0]!)}
                                    >
                                        {t("channels.reconnect")}
                                    </SofaButton>
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        className="poph-ch-mobile-hide"
                                        onClick={() => onManageWhatsapp(whatsappChannels[0]!)}
                                    >
                                        {t("channels.details")}
                                    </SofaButton>
                                </>
                            )}
                        </div>
                    )}

                    {whatsappChannels.length === 0 && (
                        <div className="poph-ch-card__actions">
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                icon={<IconPlus size={14} aria-hidden="true" />}
                                onClick={onAddNumber}
                            >
                                {t("channels.connect")}
                            </SofaButton>
                        </div>
                    )}
                </SofaCard>

                <SofaCard
                    padding="lg"
                    className={`poph-ch-card ${siteEnabled ? "" : "poph-ch-card--muted"}`}
                >
                    <div className="poph-ch-card__top">
                        <span className="poph-ch-card__icon poph-ch-card__icon--site">
                            <IconGlobe size={20} aria-hidden="true" />
                        </span>
                        <div className="poph-ch-card__titlebox">
                            <h2 className="poph-ch-card__title">{t("channels.siteName")}</h2>
                            <SofaStatusIndicator tone={siteEnabled ? "success" : "muted"}>
                                {siteEnabled
                                    ? t("channels.siteActive")
                                    : t("channels.siteUnavailable")}
                            </SofaStatusIndicator>
                        </div>
                    </div>

                    {siteEnabled && site !== null ? (
                        <>
                            <div className="poph-ch-detail">
                                <div className="poph-ch-detail__row">
                                    <span className="poph-ch-detail__label">
                                        {t("channels.siteAddress")}
                                    </span>
                                    <span className="poph-ch-detail__value">{site.url}</span>
                                </div>
                                <div className="poph-ch-detail__row">
                                    <span className="poph-ch-detail__label">
                                        {t("channels.assistantLabel")}
                                    </span>
                                    {siteAgent !== null ? (
                                        <AgentChip
                                            name={siteAgent.name}
                                            onClick={() =>
                                                navigate(agentKnowledgePath(orgId, siteAgent.id))
                                            }
                                        />
                                    ) : (
                                        <SofaTag tier="default">
                                            {t("channels.noAssistant")}
                                        </SofaTag>
                                    )}
                                </div>
                                {site.department !== null && (
                                    <div className="poph-ch-detail__row">
                                        <span className="poph-ch-detail__label">
                                            {t("channels.departmentLabel", {
                                                department: site.department.name,
                                            })}
                                        </span>
                                    </div>
                                )}
                                <div className="poph-ch-detail__row">
                                    <span className="poph-ch-detail__label">
                                        {t("channels.lastActivityLabel")}
                                    </span>
                                    <span className="poph-ch-detail__value">
                                        {siteAgent === null
                                            ? "—"
                                            : relative(siteAgent.updated_at, t)}
                                    </span>
                                </div>
                            </div>
                            <p className="poph-ch-card__mobile-line">
                                {site.url} · {siteAgent?.name ?? t("channels.noAssistant")}
                                {site.department !== null
                                    ? ` · ${t("channels.departmentLabel", {
                                          department: site.department.name,
                                      })}`
                                    : ""}
                            </p>
                            <p className="poph-ch-card__hint">{t("channels.siteHint")}</p>
                            <div className="poph-ch-card__actions">
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    className="poph-ch-mobile-hide"
                                    icon={<IconExternalLink size={14} />}
                                    onClick={() => onOpenSite(site)}
                                >
                                    {t("channels.openChatbot")}
                                </SofaButton>
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    icon={<IconLink size={14} />}
                                    onClick={() => onCopySite(site)}
                                >
                                    {t("channels.copyCode")}
                                </SofaButton>
                            </div>
                        </>
                    ) : (
                        <>
                            <div className="poph-ch-card__panel poph-ch-card__panel--empty poph-ch-card__panel--site-off">
                                <p className="poph-ch-card__empty-title">
                                    {t("channels.siteNotConfiguredTitle")}
                                </p>
                                <p className="poph-ch-card__empty-body">
                                    {t("channels.siteNotConfiguredBody")}
                                </p>
                            </div>
                            <div className="poph-ch-card__actions">
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    icon={<IconArrowRight size={14} />}
                                    onClick={() =>
                                        navigate(`/orgs/${encodeURIComponent(orgId)}/empresa`)
                                    }
                                >
                                    {t("channels.configureInCompany")}
                                </SofaButton>
                            </div>
                        </>
                    )}
                </SofaCard>

                <SofaCard padding="lg" className="poph-ch-card">
                    <div className="poph-ch-card__top">
                        <span className="poph-ch-card__icon poph-ch-card__icon--element">
                            <IconLink size={20} aria-hidden="true" />
                        </span>
                        <div className="poph-ch-card__titlebox">
                            <h2 className="poph-ch-card__title">{t("channels.elementName")}</h2>
                            <SofaStatusIndicator
                                tone={elementOn ? (elementConnected ? "success" : "attention") : "muted"}
                            >
                                {elementOn
                                    ? elementConnected
                                        ? t("channels.elementConnected")
                                        : t("channels.statusNeedsAttention")
                                    : t("channels.elementDisconnected")}
                            </SofaStatusIndicator>
                        </div>
                    </div>
                    <div className="poph-ch-card__panel poph-ch-card__panel--element">
                        <p className="poph-ch-card__panel-title">
                            {elementOn ? t("channels.elementConnected") : t("channels.elementName")}
                        </p>
                        <p className="poph-ch-card__panel-body">
                            {elementOn
                                ? t("channels.elementConnectedBody")
                                : t("channels.elementBody")}
                        </p>
                    </div>
                    <p className="poph-ch-card__mobile-line">
                        {elementOn ? t("channels.elementConnected") : t("channels.elementBody")}
                    </p>
                    <p className="poph-ch-card__hint">{t("channels.elementHint")}</p>
                    <div className="poph-ch-card__actions">
                        <SofaButton
                            variant="secondary"
                            size="sm"
                            onClick={onOpenElement}
                        >
                            {elementOn ? t("channels.manage") : t("channels.connectElement")}
                        </SofaButton>
                        <SofaButton
                            variant="subtle"
                            size="sm"
                            className="poph-ch-mobile-hide"
                            icon={<IconArrowRight size={14} />}
                            onClick={onOpenElement}
                        >
                            {t("channels.details")}
                        </SofaButton>
                    </div>
                </SofaCard>
            </div>

            <section className="poph-ch-how" aria-labelledby="poph-ch-how-title">
                <h2 id="poph-ch-how-title" className="poph-ch-how__title">
                    {t("channels.howItWorks")}
                </h2>
                <div className="poph-ch-how__grid">
                    <HowStep
                        icon={<IconPhone size={15} aria-hidden="true" />}
                        title={t("channels.step1Title")}
                        body={t("channels.step1Body")}
                    />
                    <HowStep
                        icon={<IconBot size={15} aria-hidden="true" />}
                        title={t("channels.step2Title")}
                        body={t("channels.step2Body")}
                    />
                    <HowStep
                        icon={<IconPlay size={15} aria-hidden="true" />}
                        title={t("channels.step3Title")}
                        body={t("channels.step3Body")}
                    />
                </div>
            </section>
        </>
    );
}

function WhatsappDetails({
    connection,
    onOpenAgent,
}: {
    connection: WhatsappConnection;
    onOpenAgent: () => void;
}) {
    const { translate: t } = useI18n();
    const stopped = !connection.connected;
    return (
        <>
            <p className="poph-ch-card__mobile-line">
                {formatPhone(connection.phone) || t("whatsapp.noPhone")} ·{" "}
                {connection.agent?.name ?? t("channels.noAssistant")}
                {connection.department !== null
                    ? ` · ${t("channels.departmentLabel", {
                          department: connection.department.name,
                      })}`
                    : ""}
            </p>
            <div className={`poph-ch-detail ${stopped ? "poph-ch-detail--danger" : ""}`}>
            <div className="poph-ch-detail__row">
                <span className="poph-ch-detail__label">{t("channels.numberLabel")}</span>
                <span className="poph-ch-detail__value">
                    {formatPhone(connection.phone) || t("whatsapp.noPhone")}
                </span>
            </div>
            <div className="poph-ch-detail__row">
                <span className="poph-ch-detail__label">{t("channels.assistantLabel")}</span>
                {connection.agent !== null ? (
                    <AgentChip name={connection.agent.name} onClick={onOpenAgent} />
                ) : (
                    <SofaTag tier="default">{t("channels.noAssistant")}</SofaTag>
                )}
            </div>
            {connection.department !== null && (
                <div className="poph-ch-detail__row">
                    <span className="poph-ch-detail__label">
                        {t("channels.departmentLabel", {
                            department: connection.department.name,
                        })}
                    </span>
                </div>
            )}
            <div className="poph-ch-detail__row">
                <span className="poph-ch-detail__label">
                    {t("channels.lastActivityLabel")}
                </span>
                <span
                    className={
                        stopped ? "poph-ch-detail__value--danger" : "poph-ch-detail__value"
                    }
                >
                    {connection.agent === null
                        ? "—"
                        : stopped
                          ? t("channels.statusStopped", {
                                when: relative(connection.agent.updated_at, t),
                            })
                          : relative(connection.agent.updated_at, t)}
                </span>
            </div>
        </div>
        </>
    );
}

function AgentChip({ name, onClick }: { name: string; onClick: () => void }) {
    return (
        <button type="button" className="poph-ch-agent" onClick={onClick}>
            <span className="poph-ch-agent__dot" aria-hidden="true" />
            {name}
        </button>
    );
}

function HowStep({
    icon,
    title,
    body,
}: {
    icon: ReactNode;
    title: string;
    body: string;
}) {
    return (
        <SofaCard padding="lg" className="poph-ch-how__card">
            <div className="poph-ch-how__top">
                {icon}
                <h3 className="poph-ch-how__card-title">{title}</h3>
            </div>
            <p className="poph-ch-how__body">{body}</p>
        </SofaCard>
    );
}

function relative(at: number, t: Translator): string {
    return relativeMoment(at, t);
}
