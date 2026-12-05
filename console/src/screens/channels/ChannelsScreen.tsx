import { useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import type { ReactNode } from "react";
import {
    IconInfo,
    IconLink,
    IconPhone,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { disconnectWhatsapp, type Integration } from "../../api/integrations";
import { useAffordance } from "../../assistant";
import { invalidateHomeData } from "../../components/shell/homeData";
import { useConsoleMode } from "../../components/shell/mode";
import { useI18n } from "../../i18n";
import { IconGlobe } from "../../components/shell/icons";
import { ChannelsHeader } from "../../components/channels/ChannelsHeader";
import { EssentialChannels, copyText, snippetFor } from "../../components/channels/EssentialChannels";
import { AdvancedChannels } from "../../components/channels/AdvancedChannels";
import { WhatsappDrawer } from "../../components/channels/WhatsappDrawer";
import { SiteDrawer } from "../../components/channels/SiteDrawer";
import { ElementDrawer } from "../../components/channels/ElementDrawer";
import { DisconnectDialog } from "../../components/channels/DisconnectDialog";
import { SchemaDrawer } from "../../components/channels/SchemaDrawer";
import {
    useChannelsData,
    useMatrixOverview,
    type SiteConnection,
    type WhatsappConnection,
} from "../../components/channels/channelData";
import type { Agent } from "../../api/agents";
import "../../styles/channels.css";

function failureText(failure: unknown): string | undefined {
    return failure instanceof Error && failure.message ? failure.message : undefined;
}

export function ChannelsScreen() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const { translate: t } = useI18n();
    const { advanced } = useConsoleMode();
    const channels = useChannelsData(orgId);
    const matrix = useMatrixOverview(orgId);
    const { home } = channels;
    const data = home.data;
    const orgName = data?.org.name ?? "";

    const [whatsappDrawer, setWhatsappDrawer] = useState<WhatsappConnection | null>(null);
    const [siteDrawer, setSiteDrawer] = useState<SiteConnection>(null);
    const [siteOpen, setSiteOpen] = useState(false);
    const [elementOpen, setElementOpen] = useState(false);
    const [schemaRow, setSchemaRow] = useState<{
        integration: Integration;
        agent: Agent;
    } | null>(null);
    const [schemaOpen, setSchemaOpen] = useState(false);
    const [disconnect, setDisconnect] = useState<WhatsappConnection | null>(null);
    const [disconnecting, setDisconnecting] = useState(false);
    const [disconnectError, setDisconnectError] = useState("");
    const [notice, setNotice] = useState("");
    const [noticeTone, setNoticeTone] = useState<"info" | "success" | "danger">("success");

    const base = `/orgs/${encodeURIComponent(orgId)}`;

    const connectPath = (agentId?: string, step?: number) => {
        const params = new URLSearchParams();
        if (agentId !== undefined) params.set("agente", agentId);
        if (step !== undefined) params.set("passo", String(step));
        const query = params.toString();
        return `${base}/channels/whatsapp/connect${query === "" ? "" : `?${query}`}`;
    };

    const elementPath = `${base}/channels/element`;

    const openConnect = () => navigate(connectPath());
    const openReconnect = (connection: WhatsappConnection) => {
        navigate(connectPath(connection.agent.id, 2));
    };

    const openSite = (site: SiteConnection) => {
        setSiteDrawer(site);
        setSiteOpen(true);
    };

    const openElement = () => setElementOpen(true);

    const openSiteConnect = () => {
        setSiteDrawer(channels.sites[0] ?? null);
        setSiteOpen(true);
    };

    const copySite = async (site: SiteConnection) => {
        if (site === null || site.url === "") {
            openSite(site);
            return;
        }
        const ok = await copyText(snippetFor(site.url, site.agent.slug));
        setNoticeTone(ok ? "success" : "danger");
        setNotice(ok ? t("channels.copied") : t("channels.copyError"));
    };

    const changeDevice = (connection: WhatsappConnection) => {
        setWhatsappDrawer(null);
        navigate(`${connectPath(connection.agent.id, 2)}&trocar=1`);
    };

    const removeConnection = async () => {
        if (disconnect === null || disconnecting) return;
        setDisconnecting(true);
        setDisconnectError("");
        try {
            await disconnectWhatsapp(
                orgId,
                disconnect.agent.id,
                disconnect.integration.id,
                disconnect.integration.version,
            );
            setDisconnect(null);
            setWhatsappDrawer(null);
            invalidateHomeData(orgId);
            home.reload();
            setNoticeTone("success");
            setNotice(t("whatsapp.disconnectedNotice"));
        } catch (failure) {
            setDisconnectError(failureText(failure) ?? t("whatsapp.disconnectError"));
        } finally {
            setDisconnecting(false);
        }
    };

    const savedIntegration = () => {
        invalidateHomeData(orgId);
        home.reload();
    };

    const openSchema = (row: { integration: Integration; agent: Agent }) => {
        setSchemaRow(row);
        setSchemaOpen(true);
    };

    const openTechnical = (connection: WhatsappConnection) => {
        setWhatsappDrawer(connection);
    };

    const whatsappTotal = channels.whatsappChannels.filter((item) => item.connected).length;
    const siteTotal = channels.sites.filter((site) => site !== null && site.url !== "").length;
    const total = advanced
        ? channels.integrations.length
        : whatsappTotal + siteTotal;
    const empty =
        channels.integrations.length === 0 && matrix.state !== null && !matrix.state.enabled;

    const channelStatus = channels.integrations.map(
        ({ integration, agent }) =>
            `${agent.name} · ${integration.kind} · ${integration.connection_state}`,
    );
    const siteStatus = channels.sites
        .filter((site): site is Exclude<SiteConnection, null> => site !== null)
        .map(
            (site) =>
                `${site.agent.name} · ${
                    site.url !== "" ? site.url : t("channels.siteUnavailable")
                }`,
        );
    const hasConnectedWhatsapp = channels.whatsappChannels.some((item) => item.connected);

    useAffordance({
        id: "channels.connect",
        kind: "commit",
        label: t("channels.connect"),
        enabled: !home.loading,
        summary: t("channels.connect"),
        commit: { risk: "R3", destructive: true },
    });

    useAffordance({
        id: "channels.disconnect",
        kind: "commit",
        label: t("whatsapp.disconnect"),
        visible: hasConnectedWhatsapp,
        enabled: !home.loading && !disconnecting,
        summary: t("whatsapp.disconnect"),
        commit: { risk: "R3", destructive: true },
    });

    useAffordance({
        id: "channels.status",
        kind: "list",
        label: t("channels.statusLabel"),
        total: channelStatus.length,
        items: channelStatus,
        enabled: !home.loading,
    });

    useAffordance({
        id: "channels.site",
        kind: "list",
        label: t("channels.siteName"),
        total: siteStatus.length,
        items: siteStatus,
        enabled: !home.loading,
    });

    return (
        <div className="poph-ch">
            <ChannelsHeader
                orgName={orgName}
                total={total}
                advanced={advanced}
                onConnectWhatsapp={openConnect}
                onOpenSite={openSiteConnect}
                onOpenElement={openElement}
                onOpenElementAdvanced={() => navigate(elementPath)}
            />

            {notice !== "" && (
                <SofaBanner
                    tone={noticeTone}
                    title={notice}
                    className="poph-ch-notice"
                    dismissLabel={t("whatsapp.close")}
                    onDismiss={() => setNotice("")}
                />
            )}

            {home.error !== null && data === null ? (
                <SofaErrorState
                    title={t("channels.loadError")}
                    details={failureText(home.error)}
                    retry={{ label: t("channels.retry"), onClick: home.reload }}
                />
            ) : home.loading && data === null ? (
                <ChannelsSkeleton />
            ) : empty ? (
                <ChannelsEmpty
                    onWhatsapp={openConnect}
                    onSite={openSiteConnect}
                    onElement={openElement}
                    onHow={() => navigate(`${base}/ajuda`)}
                />
            ) : advanced ? (
                <AdvancedChannels
                    orgId={orgId}
                    rows={channels.integrations}
                    whatsappChannels={channels.whatsappChannels}
                    sites={channels.sites}
                    matrix={matrix.state}
                    spacesCount={matrix.spaces.length}
                    onInspect={(row) => openSchema(row)}
                    onManageWhatsapp={openTechnical}
                    onSchema={openSchema}
                    onOpenElementAdvanced={() => navigate(elementPath)}
                    onOpenElement={openElement}
                />
            ) : (
                <EssentialChannels
                    orgId={orgId}
                    whatsappChannels={channels.whatsappChannels}
                    site={channels.sites[0] ?? null}
                    matrix={matrix.state}
                    onManageWhatsapp={(connection) =>
                        openTechnical(connection)
                    }
                    onReconnect={openReconnect}
                    onAddNumber={openConnect}
                    onOpenSite={openSite}
                    onCopySite={(site) => void copySite(site)}
                    onOpenElement={openElement}
                />
            )}

            <WhatsappDrawer
                open={whatsappDrawer !== null}
                orgId={orgId}
                connection={whatsappDrawer}
                advanced={advanced}
                onOpenChange={(open) => {
                    if (!open) setWhatsappDrawer(null);
                }}
                onSaved={() => savedIntegration()}
                onDisconnect={(connection) => {
                    setWhatsappDrawer(null);
                    setDisconnectError("");
                    setDisconnect(connection);
                }}
                onChangeDevice={changeDevice}
                onOpenSchema={openSchema}
            />

            <SiteDrawer
                open={siteOpen}
                orgId={orgId}
                site={siteDrawer}
                onOpenChange={setSiteOpen}
                onSaved={() => savedIntegration()}
            />

            <ElementDrawer
                open={elementOpen}
                orgId={orgId}
                state={matrix.state}
                spaces={matrix.spaces}
                departments={matrix.departments}
                onOpenChange={setElementOpen}
                onSaved={() => {
                    matrix.reload();
                    savedIntegration();
                }}
                onOpenAdvanced={() => {
                    setElementOpen(false);
                    navigate(elementPath);
                }}
            />

            <DisconnectDialog
                open={disconnect !== null}
                connection={disconnect}
                busy={disconnecting}
                error={disconnectError}
                onOpenChange={(open) => {
                    if (!open) {
                        setDisconnect(null);
                        setDisconnectError("");
                    }
                }}
                onConfirm={() => void removeConnection()}
            />

            <SchemaDrawer
                open={schemaOpen}
                orgId={orgId}
                row={schemaRow}
                onOpenChange={setSchemaOpen}
                onSaved={() => savedIntegration()}
            />
        </div>
    );
}

function ChannelsSkeleton() {
    const { translate } = useI18n();
    return (
        <div className="poph-ch-cards" role="status" aria-busy="true">
            {[0, 1, 2].map((key) => (
                <SofaCard key={key} padding="lg" className="poph-ch-card">
                    <div className="poph-ch-card__top">
                        <SofaSkeleton width={40} height={40} radius="10px" />
                        <div className="poph-ch-card__titlebox">
                            <SofaSkeleton width={120} height={16} />
                            <SofaSkeleton width={90} height={12} />
                        </div>
                    </div>
                    <SofaSkeleton width="100%" height={108} radius="10px" />
                    <SofaSkeleton width={280} height={14} />
                    <div className="poph-ch-card__actions">
                        <SofaSkeleton width={120} height={32} radius="10px" />
                        <SofaSkeleton width={100} height={32} radius="10px" />
                    </div>
                </SofaCard>
            ))}
            <span className="sofa-visually-hidden">{translate("common.loading")}</span>
        </div>
    );
}

function ChannelsEmpty({
    onWhatsapp,
    onSite,
    onElement,
    onHow,
}: {
    onWhatsapp: () => void;
    onSite: () => void;
    onElement: () => void;
    onHow: () => void;
}) {
    const { translate: t } = useI18n();
    return (
        <SofaCard padding="lg" className="poph-ch-empty">
            <span className="poph-ch-empty__icon">
                <IconPhone size={22} aria-hidden="true" />
            </span>
            <h2 className="poph-ch-empty__title">{t("channels.emptyTitle")}</h2>
            <p className="poph-ch-empty__body">{t("channels.emptyBody")}</p>
            <div className="poph-ch-empty__actions">
                <SofaButton
                    variant="primary"
                    icon={<IconPhone size={14} aria-hidden="true" />}
                    onClick={onWhatsapp}
                >
                    {t("channels.emptyAction")}
                </SofaButton>
                <SofaButton
                    variant="secondary"
                    icon={<IconInfo size={14} aria-hidden="true" />}
                    onClick={onHow}
                >
                    {t("channels.seeHowItWorks")}
                </SofaButton>
            </div>
            <div className="poph-ch-empty__options">
                <EmptyOption
                    icon={<IconPhone size={15} aria-hidden="true" />}
                    title={t("channels.emptyWhatsappTitle")}
                    body={t("channels.emptyWhatsappBody")}
                    onClick={onWhatsapp}
                />
                <EmptyOption
                    icon={<IconGlobe size={15} aria-hidden="true" />}
                    title={t("channels.emptySiteTitle")}
                    body={t("channels.emptySiteBody")}
                    onClick={onSite}
                />
                <EmptyOption
                    icon={<IconLink size={15} aria-hidden="true" />}
                    title={t("channels.emptyElementTitle")}
                    body={t("channels.emptyElementBody")}
                    onClick={onElement}
                />
            </div>
        </SofaCard>
    );
}

function EmptyOption({
    icon,
    title,
    body,
    onClick,
}: {
    icon: ReactNode;
    title: string;
    body: string;
    onClick: () => void;
}) {
    return (
        <button type="button" className="poph-ch-empty__option" onClick={onClick}>
            <span className="poph-ch-empty__option-top">
                {icon}
                <span className="poph-ch-empty__option-title">{title}</span>
            </span>
            <span className="poph-ch-empty__option-body">{body}</span>
        </button>
    );
}
