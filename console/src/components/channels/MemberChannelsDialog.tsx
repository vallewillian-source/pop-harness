import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate } from "react-router-dom";
import {
    IconPhone,
    SofaBanner,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaModal,
    SofaSkeleton,
    SofaStatusIndicator,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import {
    disconnectOrgWhatsapp,
    listOrgIntegrations,
    type Integration,
} from "../../api/integrations";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import type { I18n } from "../../i18n/types";
import { invalidateHomeData, memberOwnerActorId } from "../shell/homeData";
import {
    isConnected,
    isUnfinishedConnection,
    isWhatsappKind,
    useChannelsData,
    whatsappInstance,
    whatsappPhone,
    type WhatsappConnection,
} from "./channelData";
import { DisconnectDialog } from "./DisconnectDialog";
import { WhatsappDrawer } from "./WhatsappDrawer";
import "../../styles/channels.css";

export const INTEGRATION_UPDATED_EVENT = "integration.updated";

export type MemberChannelsDialogProps = {
    open: boolean;
    orgId: string;
    actorId: string;
    name: string;
    onOpenChange: (open: boolean) => void;
    onChanged?: () => void;
};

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
        case "awaiting_scan":
            return t("channels.statusAwaitingScan");
        case "connecting":
            return t("channels.statusConnecting");
        case "disconnected":
            return t("channels.statusDisconnected");
        default:
            return state;
    }
}

function failureText(failure: unknown, fallback: string): string {
    return failure instanceof Error && failure.message ? failure.message : fallback;
}

export function MemberChannelsDialog({
    open,
    orgId,
    actorId,
    name,
    onOpenChange,
    onChanged,
}: MemberChannelsDialogProps) {
    const { translate: t } = useI18n();
    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={t("channels.memberChannelsTitle", { name })}
            description={t("whatsapp.memberSummary", { name })}
            closeLabel={t("whatsapp.close")}
            size="md"
        >
            {open && (
                <MemberChannelsContent
                    orgId={orgId}
                    actorId={actorId}
                    name={name}
                    onClose={() => onOpenChange(false)}
                    onChanged={onChanged}
                />
            )}
        </SofaModal>
    );
}

function MemberChannelsContent({
    orgId,
    actorId,
    name,
    onClose,
    onChanged,
}: {
    orgId: string;
    actorId: string;
    name: string;
    onClose: () => void;
    onChanged?: () => void;
}) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const channels = useChannelsData(orgId);
    const [items, setItems] = useState<Integration[] | null>(null);
    const [error, setError] = useState<string | null>(null);
    const [notice, setNotice] = useState("");
    const [manageTarget, setManageTarget] = useState<WhatsappConnection | null>(null);
    const [disconnectTarget, setDisconnectTarget] = useState<WhatsappConnection | null>(
        null,
    );
    const [disconnecting, setDisconnecting] = useState(false);
    const [disconnectError, setDisconnectError] = useState("");
    const requestSeq = useRef(0);

    const load = useCallback(
        async (silent = false) => {
            const seq = requestSeq.current + 1;
            requestSeq.current = seq;
            if (!silent) {
                setItems(null);
                setError(null);
            }
            try {
                const list = await listOrgIntegrations(orgId, { owner: actorId });
                if (requestSeq.current !== seq) return;
                setItems(list);
                setError(null);
            } catch (failure) {
                if (requestSeq.current !== seq) return;
                setError(failureText(failure, t("channels.loadError")));
            }
        },
        [actorId, orgId, t],
    );

    useEffect(() => {
        void load(false);
        return () => {
            requestSeq.current += 1;
        };
    }, [load]);

    useOrgEvents(orgId, {
        loadUnread: false,
        onEvent: (event) => {
            if (event.kind !== INTEGRATION_UPDATED_EVENT) return;
            void load(true);
            onChanged?.();
        },
    });

    const connectionFor = useCallback(
        (integration: Integration): WhatsappConnection => {
            const known = channels.whatsappChannels.find(
                (item) => item.integration.id === integration.id,
            );
            if (known !== undefined) {
                return { ...known, integration };
            }
            const phone = whatsappPhone(integration);
            const state = integration.connection_state;
            return {
                integration,
                agent: null,
                department: null,
                owner: { kind: "member", person: { actorId, name } },
                phone,
                instance: whatsappInstance(integration),
                state,
                connected: isConnected(integration),
                unfinished: isUnfinishedConnection(phone, state, integration.id),
            };
        },
        [actorId, channels.whatsappChannels, name],
    );

    const ownerActorId = actorId.trim();

    const rows = useMemo(
        () =>
            (items ?? []).filter(
                (integration) =>
                    isWhatsappKind(integration.kind) &&
                    memberOwnerActorId(integration) === ownerActorId,
            ),
        [items, ownerActorId],
    );

    const openConnect = () => {
        const params = new URLSearchParams();
        params.set("owner", actorId);
        params.set("novo", "1");
        params.set("from", "team");
        onClose();
        navigate(
            `/orgs/${encodeURIComponent(orgId)}/channels/whatsapp/connect?${params.toString()}`,
        );
    };

    const changeDevice = (integrationId: string) => {
        const params = new URLSearchParams();
        params.set("integration", integrationId);
        params.set("passo", "2");
        params.set("trocar", "1");
        params.set("from", "team");
        setManageTarget(null);
        onClose();
        navigate(
            `/orgs/${encodeURIComponent(orgId)}/channels/whatsapp/connect?${params.toString()}`,
        );
    };

    const saved = () => {
        invalidateHomeData(orgId);
        channels.home.reload();
        onChanged?.();
        void load(true);
    };

    const confirmDisconnect = async () => {
        if (disconnectTarget === null || disconnecting) return;
        setDisconnecting(true);
        setDisconnectError("");
        try {
            await disconnectOrgWhatsapp(
                orgId,
                disconnectTarget.integration.id,
                disconnectTarget.integration.version,
            );
            setDisconnectTarget(null);
            setNotice(t("whatsapp.disconnectedNotice"));
            invalidateHomeData(orgId);
            channels.home.reload();
            onChanged?.();
            await load(true);
        } catch (failure) {
            setDisconnectError(failureText(failure, t("whatsapp.disconnectError")));
        } finally {
            setDisconnecting(false);
        }
    };

    return (
        <div className="poph-ch-member-channels">
            {notice !== "" && (
                <SofaBanner
                    tone="success"
                    title={notice}
                    dismissLabel={t("whatsapp.close")}
                    onDismiss={() => setNotice("")}
                />
            )}
            {error !== null ? (
                <SofaErrorState
                    title={t("channels.loadError")}
                    description={error}
                    retry={{ label: t("channels.retry"), onClick: () => void load(false) }}
                />
            ) : items === null ? (
                <div
                    className="poph-ch-member-channels__loading"
                    role="status"
                    aria-busy="true"
                >
                    <SofaSkeleton height={72} radius="12px" />
                    <SofaSkeleton height={72} radius="12px" />
                    <span className="sofa-visually-hidden">{t("common.loading")}</span>
                </div>
            ) : rows.length === 0 ? (
                <SofaEmptyState
                    icon={<IconPhone size={22} aria-hidden="true" />}
                    title={t("channels.memberChannelsEmptyTitle", { name })}
                    description={t("channels.memberChannelsEmptyBody", { name })}
                    action={
                        <SofaButton
                            variant="primary"
                            icon={<IconPhone size={14} aria-hidden="true" />}
                            onClick={openConnect}
                        >
                            {t("channels.memberChannelsConnectWhatsapp")}
                        </SofaButton>
                    }
                />
            ) : (
                <div className="poph-ch-member-channels__list">
                    {rows.map((integration) => {
                        const state = integration.connection_state;
                        const phone =
                            formatPhone(whatsappPhone(integration)) ||
                            t("whatsapp.noPhone");
                        return (
                            <div
                                key={integration.id}
                                className="poph-ch-member-channels__row"
                                data-integration-id={integration.id}
                            >
                                <div className="poph-ch-member-channels__info">
                                    <span className="poph-ch-member-channels__phone">
                                        {phone}
                                    </span>
                                    <SofaStatusIndicator tone={stateTone(state)}>
                                        {stateLabel(state, t)}
                                    </SofaStatusIndicator>
                                </div>
                                <div className="poph-ch-member-channels__actions">
                                    <SofaButton
                                        variant="secondary"
                                        size="sm"
                                        onClick={() => {
                                            setNotice("");
                                            setManageTarget(connectionFor(integration));
                                        }}
                                    >
                                        {t("channels.manage")}
                                    </SofaButton>
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        onClick={() => changeDevice(integration.id)}
                                    >
                                        {t("channels.memberChannelsChangeDevice")}
                                    </SofaButton>
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        onClick={() => {
                                            setNotice("");
                                            setDisconnectError("");
                                            setDisconnectTarget(connectionFor(integration));
                                        }}
                                    >
                                        {t("channels.memberChannelsDisconnect")}
                                    </SofaButton>
                                </div>
                            </div>
                        );
                    })}
                </div>
            )}
            <WhatsappDrawer
                open={manageTarget !== null}
                orgId={orgId}
                connection={manageTarget}
                advanced={false}
                agents={channels.home.data?.agents ?? []}
                departments={channels.home.data?.departments ?? []}
                onOpenChange={(open) => {
                    if (!open) setManageTarget(null);
                }}
                onSaved={saved}
                onDisconnect={(connection) => {
                    setManageTarget(null);
                    setDisconnectError("");
                    setDisconnectTarget(connection);
                }}
                onChangeDevice={(connection) => changeDevice(connection.integration.id)}
                onOpenSchema={() => undefined}
            />
            <DisconnectDialog
                open={disconnectTarget !== null}
                connection={disconnectTarget}
                busy={disconnecting}
                error={disconnectError}
                onOpenChange={(open) => {
                    if (!open && !disconnecting) {
                        setDisconnectTarget(null);
                        setDisconnectError("");
                    }
                }}
                onConfirm={() => void confirmDisconnect()}
            />
        </div>
    );
}

