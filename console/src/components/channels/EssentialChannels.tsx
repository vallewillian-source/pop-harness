import {
    IconArrowRight,
    IconBot,
    IconExternalLink,
    IconLink,
    IconMoreHorizontal,
    IconPhone,
    IconPlay,
    IconPlus,
    IconRefresh,
    SofaAvatar,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaConfirmDialog,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
    SofaTag,
    type SofaMenuItemSpec,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { useNavigate } from "react-router-dom";
import { useState, type ReactNode } from "react";
import type { Agent } from "../../api/agents";
import type { MatrixState } from "../../api/matrix";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import { IconGlobe } from "../shell/icons";
import { useMediaQuery } from "../inbox/responsive";
import type { I18n } from "../../i18n/types";
import type { ChannelOwner, SiteConnection, WhatsappConnection } from "./channelData";
import {
    findConnectedNumberConflict,
    isUnfinishedConnection,
    ownerName,
    relativeMoment,
    whatsappPhone,
} from "./channelData";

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
    onDisconnect?: (connection: WhatsappConnection) => void;
    onDiscard?: (connection: WhatsappConnection) => void | Promise<void>;
    onOpenSite: (site: SiteConnection) => void;
    onCopySite: (site: SiteConnection) => void;
    onOpenElement: () => void;
    contactSourceIds?: readonly string[];
    onOpenContacts?: (integrationId: string) => void;
};

function isPendingConnection(connection: WhatsappConnection): boolean {
    if (connection.unfinished !== undefined) return connection.unfinished;
    return isUnfinishedConnection(
        connection.phone,
        connection.state,
        connection.integration.id,
    );
}

export function EssentialChannels({
    orgId,
    whatsappChannels,
    site,
    matrix,
    onManageWhatsapp,
    onReconnect,
    onAddNumber,
    onDisconnect,
    onDiscard,
    onOpenSite,
    onCopySite,
    onOpenElement,
    contactSourceIds = [],
    onOpenContacts,
}: EssentialChannelsProps) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const compact = useMediaQuery("(max-width: 780px)");
    const [discardTarget, setDiscardTarget] = useState<WhatsappConnection | null>(null);
    const [discarding, setDiscarding] = useState(false);
    const [discardError, setDiscardError] = useState("");
    const connected = whatsappChannels.filter((item) => item.connected);
    const attention = whatsappChannels.filter((item) => !item.connected);
    const siteAgent = site !== null ? site.agent : null;
    const siteEnabled = site !== null && site.url !== "";
    const elementOn = matrix?.enabled === true;
    const elementConnected = matrix?.connected === true;
    const first = whatsappChannels[0];
    const firstPending = first !== undefined && isPendingConnection(first);
    const hasContacts = (integrationId: string): boolean =>
        contactSourceIds.includes(integrationId) && onOpenContacts !== undefined;
    const singleHasContacts = first !== undefined && hasContacts(first.integration.id);

    const conflictFor = (connection: WhatsappConnection): { channelName: string } | null => {
        if (!connection.connected) return null;
        const holder = findConnectedNumberConflict(
            whatsappChannels.map((item) => item.integration),
            connection.integration.id,
            connection.phone || whatsappPhone(connection.integration),
        );
        if (holder === null) return null;
        const other = whatsappChannels.find((item) => item.integration.id === holder.id);
        if (other !== undefined && other.owner.kind === "member") {
            return {
                channelName: t("channels.memberLineName", {
                    name: other.owner.person.name,
                }),
            };
        }
        if (other !== undefined && other.owner.kind === "agent") {
            return { channelName: other.owner.agent.name };
        }
        return { channelName: t("channels.noAssistant") };
    };

    const openAgent = (agent: Agent) => {
        navigate(agentKnowledgePath(orgId, agent.id));
    };

    const requestDiscard = (connection: WhatsappConnection) => {
        setDiscardError("");
        setDiscardTarget(connection);
    };

    const confirmDiscard = async () => {
        if (discardTarget === null || discarding) return;
        setDiscarding(true);
        setDiscardError("");
        try {
            if (onDiscard !== undefined) await onDiscard(discardTarget);
            setDiscardTarget(null);
        } catch (failure) {
            setDiscardError(
                failure instanceof Error && failure.message
                    ? failure.message
                    : t("whatsapp.discardError"),
            );
        } finally {
            setDiscarding(false);
        }
    };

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
                                        first === undefined
                                            ? "muted"
                                            : firstPending
                                              ? "attention"
                                              : stateTone(first.state)
                                    }
                                >
                                    {first === undefined
                                        ? t("channels.statusDisconnected")
                                        : firstPending
                                          ? t("channels.pendingConnection")
                                          : stateLabel(first.state, t)}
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

                    {whatsappChannels.length === 1 && first !== undefined && !firstPending && (
                        <WhatsappDetails
                            connection={first}
                            onOpenAgent={openAgent}
                            onChooseOwner={() => onManageWhatsapp(first)}
                        />
                    )}

                    {whatsappChannels.length === 1 && first !== undefined && firstPending && (
                        <div className="poph-ch-card__connections">
                            <ConnectionRow
                                connection={first}
                                pending
                                conflict={null}
                                compact={compact}
                                onOpenAgent={openAgent}
                                onManage={onManageWhatsapp}
                                onReconnect={onReconnect}
                                onDisconnect={onDisconnect}
                                onDiscard={requestDiscard}
                                hasContacts={hasContacts(first.integration.id)}
                                onOpenContacts={onOpenContacts}
                            />
                        </div>
                    )}

                    {whatsappChannels.length > 1 && (
                        <div className="poph-ch-card__connections">
                            {whatsappChannels.map((connection) => (
                                <ConnectionRow
                                    key={connection.integration.id}
                                    connection={connection}
                                    pending={isPendingConnection(connection)}
                                    conflict={conflictFor(connection)}
                                    compact={compact}
                                    onOpenAgent={openAgent}
                                    onManage={onManageWhatsapp}
                                    onReconnect={onReconnect}
                                    onDisconnect={onDisconnect}
                                    onDiscard={requestDiscard}
                                    hasContacts={hasContacts(connection.integration.id)}
                                    onOpenContacts={onOpenContacts}
                                />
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

                    {whatsappChannels.length === 1 && first !== undefined && !firstPending && (
                        <p className="poph-ch-card__hint">
                            {first.connected
                                ? t("channels.whatsappHint")
                                : t("channels.reconnectHint")}
                        </p>
                    )}
                    {whatsappChannels.length === 1 && first !== undefined && !firstPending && (
                        <div className="poph-ch-card__actions">
                            {first.connected ? (
                                <>
                                    {singleHasContacts && (
                                        <SofaButton
                                            variant="secondary"
                                            size="sm"
                                            onClick={() =>
                                                onOpenContacts?.(first.integration.id)
                                            }
                                        >
                                            {t("contacts.title")}
                                        </SofaButton>
                                    )}
                                    <SofaButton
                                        variant="secondary"
                                        size="sm"
                                        onClick={() => onManageWhatsapp(first)}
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
                                        onClick={() => onReconnect(first)}
                                    >
                                        {t("channels.reconnect")}
                                    </SofaButton>
                                    {singleHasContacts && (
                                        <SofaButton
                                            variant="secondary"
                                            size="sm"
                                            onClick={() =>
                                                onOpenContacts?.(first.integration.id)
                                            }
                                        >
                                            {t("contacts.title")}
                                        </SofaButton>
                                    )}
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        className="poph-ch-mobile-hide"
                                        onClick={() => onManageWhatsapp(first)}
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

            {discardTarget !== null && (
                <SofaConfirmDialog
                    open
                    onOpenChange={(open) => {
                        if (!open) {
                            setDiscardTarget(null);
                            setDiscardError("");
                        }
                    }}
                    title={t("whatsapp.discardTitle")}
                    description={t("whatsapp.discardText")}
                    confirmLabel={t("channels.discardConnection")}
                    cancelLabel={t("whatsapp.cancel")}
                    closeLabel={t("whatsapp.close")}
                    tone="danger"
                    loading={discarding}
                    onConfirm={() => void confirmDiscard()}
                >
                    {discardError !== "" && (
                        <SofaBanner tone="danger" title={t("whatsapp.discardError")}>
                            {discardError}
                        </SofaBanner>
                    )}
                </SofaConfirmDialog>
            )}
        </>
    );
}

function ConnectionRow({
    connection,
    pending,
    conflict,
    compact,
    onOpenAgent,
    onManage,
    onReconnect,
    onDisconnect,
    onDiscard,
    hasContacts,
    onOpenContacts,
}: {
    connection: WhatsappConnection;
    pending: boolean;
    conflict: { channelName: string } | null;
    compact: boolean;
    onOpenAgent: (agent: Agent) => void;
    onManage: (connection: WhatsappConnection) => void;
    onReconnect: (connection: WhatsappConnection) => void;
    onDisconnect?: (connection: WhatsappConnection) => void;
    onDiscard: (connection: WhatsappConnection) => void;
    hasContacts?: boolean;
    onOpenContacts?: (integrationId: string) => void;
}) {
    const { translate: t } = useI18n();
    const phone = formatPhone(connection.phone) || t("whatsapp.noPhone");
    const menuItems: SofaMenuItemSpec[] = [];
    if (hasContacts === true && onOpenContacts !== undefined) {
        menuItems.push({
            id: "contacts",
            label: t("contacts.title"),
            onSelect: () => onOpenContacts(connection.integration.id),
        });
    }
    if (pending) {
        menuItems.push({
            id: "continue",
            label: t("channels.continueConnection"),
            onSelect: () => onReconnect(connection),
        });
        menuItems.push({
            id: "discard",
            label: t("channels.discardConnection"),
            danger: true,
            onSelect: () => onDiscard(connection),
        });
    } else {
        if (!connection.connected) {
            menuItems.push({
                id: "reconnect",
                label: t("channels.reconnect"),
                onSelect: () => onReconnect(connection),
            });
        }
        menuItems.push({
            id: "manage",
            label: t("channels.manage"),
            onSelect: () => onManage(connection),
        });
        if (connection.connected) {
            menuItems.push({
                id: "disconnect",
                label: t("whatsapp.disconnect"),
                danger: true,
                onSelect: () => onDisconnect?.(connection),
            });
        }
    }
    if (conflict !== null) {
        menuItems.push({
            id: "conflict-disconnect",
            label: t("whatsapp.numberInUseDisconnect"),
            danger: true,
            onSelect: () => onDisconnect?.(connection),
        });
    }

    return (
        <div
            className="poph-ch-card__connection"
            data-integration-id={connection.integration.id}
        >
            <div className="poph-ch-card__connection-row">
                <div className="poph-ch-card__connection-info">
                    <span className="poph-ch-card__connection-phone">{phone}</span>
                    {pending ? (
                        <SofaStatusIndicator tone="attention">
                            {t("channels.pendingConnection")}
                        </SofaStatusIndicator>
                    ) : (
                        <SofaStatusIndicator tone={stateTone(connection.state)}>
                            {stateLabel(connection.state, t)}
                        </SofaStatusIndicator>
                    )}
                    <div className="poph-ch-card__connection-meta">
                        <OwnerChip
                            owner={connection.owner}
                            onOpenAgent={onOpenAgent}
                            onChooseOwner={() => onManage(connection)}
                        />
                        {connection.department !== null && (
                            <span className="poph-ch-card__connection-department">
                                {t("channels.departmentLabel", {
                                    department: connection.department.name,
                                })}
                            </span>
                        )}
                    </div>
                </div>
                {compact && (
                    <SofaMenu
                        align="end"
                        label={t("channels.columnActions")}
                        items={menuItems}
                        trigger={
                            <SofaIconButton
                                label={t("channels.columnActions")}
                                size={28}
                            >
                                <IconMoreHorizontal size={15} aria-hidden="true" />
                            </SofaIconButton>
                        }
                    />
                )}
            </div>
            {!compact && (
                <div className="poph-ch-card__connection-actions">
                    {pending ? (
                        <>
                            <SofaButton
                                variant="primary"
                                size="sm"
                                onClick={() => onReconnect(connection)}
                            >
                                {t("channels.continueConnection")}
                            </SofaButton>
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                onClick={() => onDiscard(connection)}
                            >
                                {t("channels.discardConnection")}
                            </SofaButton>
                            {hasContacts === true && onOpenContacts !== undefined && (
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    onClick={() => onOpenContacts(connection.integration.id)}
                                >
                                    {t("contacts.title")}
                                </SofaButton>
                            )}
                        </>
                    ) : (
                        <>
                            {!connection.connected && (
                                <SofaButton
                                    variant="primary"
                                    size="sm"
                                    onClick={() => onReconnect(connection)}
                                >
                                    {t("channels.reconnect")}
                                </SofaButton>
                            )}
                            {hasContacts === true && onOpenContacts !== undefined && (
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    onClick={() => onOpenContacts(connection.integration.id)}
                                >
                                    {t("contacts.title")}
                                </SofaButton>
                            )}
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={() => onManage(connection)}
                            >
                                {t("channels.manage")}
                            </SofaButton>
                            {connection.connected && (
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    onClick={() => onDisconnect?.(connection)}
                                >
                                    {t("whatsapp.disconnect")}
                                </SofaButton>
                            )}
                        </>
                    )}
                </div>
            )}
            {conflict !== null && (
                <div className="poph-ch-card__conflict" role="alert">
                    <SofaBanner tone="danger" title={t("whatsapp.numberInUseTitle")}>
                        <p className="poph-ch-card__conflict-text">
                            {t("whatsapp.numberInUseSameOrg", {
                                phone,
                                channel: conflict.channelName,
                            })}
                        </p>
                        {!compact && (
                            <SofaButton
                                variant="danger"
                                size="sm"
                                onClick={() => onDisconnect?.(connection)}
                            >
                                {t("whatsapp.numberInUseDisconnect")}
                            </SofaButton>
                        )}
                    </SofaBanner>
                </div>
            )}
        </div>
    );
}

function WhatsappDetails({
    connection,
    onOpenAgent,
    onChooseOwner,
}: {
    connection: WhatsappConnection;
    onOpenAgent: (agent: Agent) => void;
    onChooseOwner: () => void;
}) {
    const { translate: t } = useI18n();
    const stopped = !connection.connected;
    return (
        <>
            <p className="poph-ch-card__mobile-line">
                {formatPhone(connection.phone) || t("whatsapp.noPhone")} ·{" "}
                {ownerName(connection.owner) ?? t("channels.noOwner")}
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
                <span className="poph-ch-detail__label">{t("channels.answeredBy")}</span>
                <OwnerChip
                    owner={connection.owner}
                    onOpenAgent={onOpenAgent}
                    onChooseOwner={onChooseOwner}
                />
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

function OwnerChip({
    owner,
    onOpenAgent,
    onChooseOwner,
}: {
    owner: ChannelOwner;
    onOpenAgent: (agent: Agent) => void;
    onChooseOwner: () => void;
}) {
    const { translate: t } = useI18n();
    if (owner.kind === "agent") {
        return <AgentChip name={owner.agent.name} onClick={() => onOpenAgent(owner.agent)} />;
    }
    if (owner.kind === "member") {
        return (
            <span className="poph-ch-member">
                <SofaAvatar name={owner.person.name} size={24} identity="members" />
                <span className="poph-ch-member__name">{owner.person.name}</span>
            </span>
        );
    }
    return (
        <span className="poph-ch-owner-warning-group">
            <span className="poph-ch-owner-warning">{t("channels.noOwner")}</span>
            <button type="button" className="poph-ch-owner-action" onClick={onChooseOwner}>
                {t("channels.chooseOwner")}
            </button>
        </span>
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
