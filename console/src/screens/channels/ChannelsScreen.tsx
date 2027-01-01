import { useEffect, useMemo, useState } from "react";
import { useNavigate, useParams } from "react-router-dom";
import {
    SofaBanner,
    SofaCard,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import {
    deleteOrgIntegration,
    disconnectOrgWhatsapp,
    type Integration,
} from "../../api/integrations";
import { useAffordance } from "../../assistant";
import { invalidateHomeData } from "../../components/shell/homeData";
import { useConsoleMode } from "../../components/shell/mode";
import { useSession } from "../../session/Session";
import { actorIdForUserId } from "../../components/internal/internalData";
import { useI18n } from "../../i18n";
import { ChannelsEmptyState } from "../../components/channels/ChannelsEmptyState";
import { ChannelsHeader } from "../../components/channels/ChannelsHeader";
import { EssentialChannels, copyText, snippetFor } from "../../components/channels/EssentialChannels";
import { AdvancedChannels } from "../../components/channels/AdvancedChannels";
import { WhatsappDrawer } from "../../components/channels/WhatsappDrawer";
import { SiteDrawer } from "../../components/channels/SiteDrawer";
import { ElementDrawer } from "../../components/channels/ElementDrawer";
import { DisconnectDialog } from "../../components/channels/DisconnectDialog";
import { SchemaDrawer } from "../../components/channels/SchemaDrawer";
import { ChannelContactsModal } from "../../components/contacts/ChannelContactsModal";
import { listContactSources, type ContactSource } from "../../api/contacts";
import {
    ownerName,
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
    const { canWrite, session, canAdmin } = useSession();
    const channels = useChannelsData(orgId);
    const matrix = useMatrixOverview(orgId);
    const { home } = channels;
    const data = home.data;

    const [whatsappDrawer, setWhatsappDrawer] = useState<WhatsappConnection | null>(null);
    const [siteDrawer, setSiteDrawer] = useState<SiteConnection>(null);
    const [siteOpen, setSiteOpen] = useState(false);
    const [elementOpen, setElementOpen] = useState(false);
    const [schemaRow, setSchemaRow] = useState<{
        integration: Integration;
        agent: Agent | null;
    } | null>(null);
    const [schemaOpen, setSchemaOpen] = useState(false);
    const [disconnect, setDisconnect] = useState<WhatsappConnection | null>(null);
    const [disconnecting, setDisconnecting] = useState(false);
    const [disconnectError, setDisconnectError] = useState("");
    const [notice, setNotice] = useState("");
    const [noticeTone, setNoticeTone] = useState<"info" | "success" | "danger">("success");
    const [contactSources, setContactSources] = useState<ContactSource[]>([]);
    const [contactChannel, setContactChannel] = useState<ContactSource | null>(null);

    useEffect(() => {
        let active = true;
        const controller = new AbortController();
        listContactSources(orgId, { signal: controller.signal })
            .then((items) => {
                if (active) setContactSources(items);
            })
            .catch(() => {
                if (active) setContactSources([]);
            });
        return () => {
            active = false;
            controller.abort();
        };
    }, [orgId]);

    const contactSourceIds = useMemo(
        () => contactSources.map((source) => source.integration_id),
        [contactSources],
    );

    const base = `/orgs/${encodeURIComponent(orgId)}`;

    const connectPath = (
        query: {
            agent?: string | null;
            integration?: string;
            step?: number;
            isNew?: boolean;
            replaceDevice?: boolean;
        } = {},
    ) => {
        const params = new URLSearchParams();
        if (query.isNew === true) params.set("novo", "1");
        if (query.agent === null) params.set("agente", "none");
        else if (query.agent !== undefined) params.set("agente", query.agent);
        if (query.integration !== undefined) params.set("integration", query.integration);
        if (query.step !== undefined) params.set("passo", String(query.step));
        if (query.replaceDevice === true) params.set("trocar", "1");
        const serialized = params.toString();
        return `${base}/channels/whatsapp/connect${serialized === "" ? "" : `?${serialized}`}`;
    };

    const elementPath = `${base}/channels/element`;

    const openConnect = () => navigate(connectPath({ isNew: true }));
    const openReconnect = (connection: WhatsappConnection) => {
        navigate(
            connectPath({
                integration: connection.integration.id,
                step: 2,
            }),
        );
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
        const ok = await copyText(snippetFor(site.url, site.agent?.slug ?? ""));
        setNoticeTone(ok ? "success" : "danger");
        setNotice(ok ? t("channels.copied") : t("channels.copyError"));
    };

    const changeDevice = (connection: WhatsappConnection) => {
        setWhatsappDrawer(null);
        navigate(
            connectPath({
                integration: connection.integration.id,
                step: 2,
                replaceDevice: true,
            }),
        );
    };

    const removeConnection = async () => {
        if (disconnect === null || disconnecting) return;
        setDisconnecting(true);
        setDisconnectError("");
        try {
            await disconnectOrgWhatsapp(
                orgId,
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

    const discardedConnection = async (connection: WhatsappConnection) => {
        await deleteOrgIntegration(orgId, connection.integration.id);
        invalidateHomeData(orgId);
        home.reload();
    };

    const savedIntegration = () => {
        invalidateHomeData(orgId);
        home.reload();
    };

    const openSchema = (row: { integration: Integration; agent: Agent | null }) => {
        setSchemaRow(row);
        setSchemaOpen(true);
    };

    const openTechnical = (connection: WhatsappConnection) => {
        setWhatsappDrawer(connection);
    };

    const openContacts = (integrationId: string) => {
        const found = contactSources.find((source) => source.integration_id === integrationId);
        if (found !== undefined) setContactChannel(found);
    };

    const reconnectContactChannel = () => {
        const current = contactChannel;
        setContactChannel(null);
        if (current === null) return;
        navigate(connectPath({ integration: current.integration_id, step: 2 }));
    };

    const whatsappTotal = channels.whatsappChannels.filter((item) => item.connected).length;
    const siteTotal = channels.sites.filter((site) => site !== null && site.url !== "").length;
    const total = advanced
        ? channels.integrations.length
        : whatsappTotal + siteTotal;
    const empty =
        channels.integrations.length === 0 && matrix.state !== null && !matrix.state.enabled;

    const awaitingMatrix = channels.integrations.length === 0 && matrix.state === null && matrix.loading;

    const channelStatus = channels.integrations.map(
        ({ integration, owner }) =>
            `${ownerName(owner) ?? t("channels.noOwner")} · ${integration.kind} · ${integration.connection_state}`,
    );
    const siteStatus = channels.sites
        .filter((site): site is Exclude<SiteConnection, null> => site !== null)
        .map(
            (site) =>
                `${site.agent?.name ?? t("channels.noAssistant")} · ${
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
                total={total}
                advanced={advanced}
                canConnect={canWrite && !empty && !awaitingMatrix}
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
                <ChannelsEmptyState
                    hasAssistant={(data?.agents ?? []).some((agent) => agent.status === "active")}
                    canWrite={canWrite}
                    onConnect={openConnect}
                    onCreateAssistant={() => navigate(`${base}/agents/new`)}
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
                    contactSourceIds={contactSourceIds}
                    onOpenContacts={openContacts}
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
                    onDisconnect={(connection) => {
                        setDisconnectError("");
                        setDisconnect(connection);
                    }}
                    onDiscard={discardedConnection}
                    onOpenSite={openSite}
                    onCopySite={(site) => void copySite(site)}
                    onOpenElement={openElement}
                    contactSourceIds={contactSourceIds}
                    onOpenContacts={openContacts}
                />
            )}

            <WhatsappDrawer
                open={whatsappDrawer !== null}
                orgId={orgId}
                connection={whatsappDrawer}
                advanced={advanced}
                agents={channels.home.data?.agents ?? []}
                departments={channels.home.data?.departments ?? []}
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

            {contactChannel !== null && (
                <ChannelContactsModal
                    open
                    onOpenChange={(open) => {
                        if (!open) setContactChannel(null);
                    }}
                    orgId={orgId}
                    source={contactChannel}
                    canWrite={canWrite}
                    canConfigureChannels={canAdmin}
                    currentActorId={
                        session?.user?.id === undefined || session.user.id === null
                            ? null
                            : actorIdForUserId(session.user.id)
                    }
                    onReconnect={reconnectContactChannel}
                />
            )}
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
