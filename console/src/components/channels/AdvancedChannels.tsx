import { useEffect, useMemo, useState } from "react";
import { createColumnHelper } from "@tanstack/react-table";
import {
    IconArrowRight,
    IconMoreHorizontal,
    IconRefresh,
    SofaButton,
    SofaCard,
    SofaErrorState,
    SofaIconButton,
    SofaMenu,
    SofaStatusIndicator,
    SofaTable,
    SofaTag,
    type SofaStatusTone,
} from "@sofacoding/sofa-ui";
import { getManifest, type PluginManifest } from "../../api/integrations";
import type { MatrixState } from "../../api/matrix";
import { useI18n } from "../../i18n";
import { formatPhone } from "../../i18n/format";
import type { ChannelIntegration, SiteConnection, WhatsappConnection } from "./channelData";
import { ownerName } from "./channelData";

type Row = ChannelIntegration;

const column = createColumnHelper<Row>();

function errorText(failure: unknown): string | undefined {
    return failure instanceof Error && failure.message ? failure.message : undefined;
}

function rawTone(state: string): SofaStatusTone {
    if (state === "connected" || state === "active") return "success";
    if (state === "awaiting_scan" || state === "connecting") return "attention";
    if (state === "disconnected") return "danger";
    return "muted";
}

function typeLabel(kind: string): string {
    if (kind === "whatsapp") return "whatsapp";
    return kind;
}

export type AdvancedChannelsProps = {
    orgId: string;
    rows: Row[];
    whatsappChannels: WhatsappConnection[];
    sites: SiteConnection[];
    matrix: MatrixState | null;
    spacesCount: number;
    onInspect: (row: Row) => void;
    onManageWhatsapp: (connection: WhatsappConnection) => void;
    onSchema: (row: Row) => void;
    onOpenElementAdvanced: () => void;
    onOpenElement: () => void;
    contactSourceIds?: readonly string[];
    onOpenContacts?: (integrationId: string) => void;
};

export function AdvancedChannels({
    orgId,
    rows,
    whatsappChannels,
    sites,
    matrix,
    spacesCount,
    onInspect,
    onManageWhatsapp,
    onSchema,
    onOpenElementAdvanced,
    onOpenElement,
    contactSourceIds = [],
    onOpenContacts,
}: AdvancedChannelsProps) {
    const { translate: t } = useI18n();
    const [manifests, setManifests] = useState<Record<string, PluginManifest | null>>({});
    const [manifestError, setManifestError] = useState<unknown>(null);
    const [manifestsTick, setManifestsTick] = useState(0);

    const kinds = useMemo(
        () => Array.from(new Set(rows.map((row) => row.integration.kind))),
        [rows],
    );

    useEffect(() => {
        let live = true;
        setManifestError(null);
        Promise.all(
            kinds.map((kind) =>
                getManifest(orgId, kind).then(
                    (manifest) => [kind, manifest] as const,
                    () => [kind, null] as const,
                ),
            ),
        )
            .then((entries) => {
                if (live) setManifests(Object.fromEntries(entries));
            })
            .catch((failure: unknown) => {
                if (live) setManifestError(failure);
            });
        return () => {
            live = false;
        };
    }, [orgId, kinds, manifestsTick]);

    const active = rows.filter((row) => row.integration.status === "active").length;
    const pluginNames = Array.from(
        new Set(
            Object.values(manifests)
                .filter((manifest): manifest is PluginManifest => manifest !== null)
                .map((manifest) => `${manifest.name} v${manifest.version}`),
        ),
    );
    const failures = matrix?.pending_failures ?? 0;
    const synapse =
        matrix === null || matrix.connected === null
            ? t("channels.technicalNoData")
            : matrix.connected
              ? t("channels.synapseSummary")
              : t("channels.statusNeedsAttention");
    const elementOn = matrix?.enabled === true;

    const inspect = (row: Row) => {
        if (row.integration.kind === "whatsapp") {
            const connection = whatsappChannels.find(
                (item) => item.integration.id === row.integration.id,
            );
            if (connection !== undefined) {
                onManageWhatsapp(connection);
                return;
            }
        }
        onInspect(row);
    };

    const columns = useMemo(
        () => [
            column.accessor((row) => row.integration.kind, {
                id: "kind",
                header: t("channels.columnIntegration"),
                size: 240,
                cell: (info) => {
                    const row = info.row.original;
                    return (
                        <div className="poph-ch-tech__identity">
                            <span className="poph-ch-tech__kind">
                                {typeLabel(row.integration.kind)}
                            </span>
                            <span className="poph-ch-tech__id">
                                {row.integration.id}
                            </span>
                        </div>
                    );
                },
            }),
            column.accessor(
                (row) => manifests[row.integration.kind]?.name ?? "",
                {
                    id: "plugin",
                    header: t("channels.columnPlugin"),
                    size: 200,
                    cell: (info) => {
                        const manifest = manifests[info.row.original.integration.kind];
                        return (
                            <span className="poph-ch-tech__mono">
                                {manifest === undefined || manifest === null
                                    ? t("channels.noPlugin")
                                    : `${manifest.name} · v${manifest.version}`}
                            </span>
                        );
                    },
                },
            ),
            column.accessor((row) => row.integration.connection_state, {
                id: "state",
                header: t("channels.columnRawState"),
                size: 130,
                cell: (info) => (
                    <SofaStatusIndicator tone={rawTone(info.getValue())}>
                        {info.getValue()}
                    </SofaStatusIndicator>
                ),
            }),
            column.accessor((row) => row.integration.has_secret, {
                id: "secret",
                header: t("channels.columnSecret"),
                size: 120,
                cell: (info) => (
                    <span className="poph-ch-tech__mono">
                        {info.getValue() ? t("channels.secretSaved") : t("channels.noSecret")}
                    </span>
                ),
            }),
            column.accessor((row) => ownerName(row.owner) ?? t("channels.noOwner"), {
                id: "owner",
                header: t("channels.columnOwner"),
                size: 170,
                cell: (info) => (
                    <span
                        className={`poph-ch-tech__agent${
                            info.row.original.owner.kind === "none"
                                ? " poph-ch-tech__owner--none"
                                : ""
                        }`}
                    >
                        {info.getValue()}
                    </span>
                ),
            }),
            column.accessor((row) => row.integration.version, {
                id: "version",
                header: t("channels.columnVersion"),
                size: 86,
                cell: (info) => (
                    <span className="poph-ch-tech__mono">
                        {t("channels.version", { version: info.getValue() })}
                    </span>
                ),
            }),
            column.display({
                id: "actions",
                header: t("channels.columnActions"),
                size: 190,
                cell: (info) => {
                    const row = info.row.original;
                    return (
                        <div className="poph-ch-tech__actions">
                            <SofaButton
                                variant="subtle"
                                size="sm"
                                onClick={() => onSchema(row)}
                            >
                                {t("channels.schema")}
                            </SofaButton>
                            <SofaMenu
                                align="end"
                                label={t("channels.columnActions")}
                                items={[
                                    {
                                        id: "inspect",
                                        label: t("channels.inspect"),
                                        onSelect: () => inspect(row),
                                    },
                                    {
                                        id: "schema",
                                        label: t("channels.schema"),
                                        onSelect: () => onSchema(row),
                                    },
                                    ...(contactSourceIds.includes(row.integration.id) &&
                                    onOpenContacts !== undefined
                                        ? [
                                              {
                                                  id: "contacts",
                                                  label: t("contacts.title"),
                                                  onSelect: () =>
                                                      onOpenContacts(row.integration.id),
                                              },
                                          ]
                                        : []),
                                ]}
                                trigger={
                                    <SofaIconButton
                                        label={t("channels.columnActions")}
                                        size={28}
                                    >
                                        <IconMoreHorizontal size={15} aria-hidden="true" />
                                    </SofaIconButton>
                                }
                            />
                        </div>
                    );
                },
            }),
        ],
        [manifests, t, onSchema, whatsappChannels, contactSourceIds, onOpenContacts],
    );

    return (
        <>
            <SofaCard padding="none" className="poph-ch-adv__summary">
                <div className="poph-ch-adv__summary-info">
                    <SofaTag tier="strong">{t("element.advancedTag")}</SofaTag>
                    <span className="poph-ch-adv__summary-text">
                        {t("channels.activeSummary", { count: active })}
                        {pluginNames.length > 0
                            ? ` · ${t("channels.pluginSummary", {
                                  plugin: pluginNames.join(" + "),
                              })}`
                            : ""}
                        {` · ${synapse}`}
                        {` · ${t("channels.failuresSummary", { count: failures })}`}
                    </span>
                </div>
                <div className="poph-ch-adv__summary-links">
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconRefresh size={14} aria-hidden="true" />}
                        onClick={() => setManifestsTick((value) => value + 1)}
                    >
                        {t("channels.refreshManifests")}
                    </SofaButton>
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        icon={<IconArrowRight size={14} aria-hidden="true" />}
                        onClick={onOpenElementAdvanced}
                    >
                        {t("channels.openElementAdvanced")}
                    </SofaButton>
                </div>
            </SofaCard>

            <div className="poph-ch-adv__cards">
                <SofaCard padding="md" className="poph-ch-adv__card">
                    <div className="poph-ch-adv__card-top">
                        <span className="poph-ch-adv__card-title">
                            WhatsApp
                            {whatsappChannels.length === 1 && whatsappChannels[0]?.phone
                                ? ` · ${formatPhone(whatsappChannels[0].phone)}`
                                : ""}
                        </span>
                        <SofaStatusIndicator
                            tone={
                                whatsappChannels.some((item) => item.connected)
                                    ? "success"
                                    : "muted"
                            }
                        >
                            {whatsappChannels.some((item) => item.connected)
                                ? t("channels.statusConnected")
                                : t("channels.statusDisconnected")}
                        </SofaStatusIndicator>
                    </div>
                    {whatsappChannels.length === 0 ? (
                        <>
                            <p className="poph-ch-adv__card-mono">
                                {t("channels.technicalNoData")}
                            </p>
                            <p className="poph-ch-adv__card-line">
                                {t("channels.noIntegrations")}
                            </p>
                        </>
                    ) : (
                        whatsappChannels.map((connection) => (
                            <div
                                className="poph-ch-adv__number"
                                key={connection.integration.id}
                            >
                                <p className="poph-ch-adv__card-mono">
                                    {connection.integration.id}
                                </p>
                                <p className="poph-ch-adv__number-phone">
                                    {formatPhone(connection.phone) || t("whatsapp.noPhone")}
                                </p>
                                <p className="poph-ch-adv__card-line">
                                    {`${ownerName(connection.owner) ?? t("channels.noOwner")} · ${connection.state}`}
                                </p>
                                <div className="poph-ch-adv__number-actions">
                                    <SofaButton
                                        variant="subtle"
                                        size="sm"
                                        onClick={() => onManageWhatsapp(connection)}
                                    >
                                        {t("channels.inspect")}
                                    </SofaButton>
                                    {contactSourceIds.includes(
                                        connection.integration.id,
                                    ) &&
                                        onOpenContacts !== undefined && (
                                            <SofaButton
                                                variant="subtle"
                                                size="sm"
                                                onClick={() =>
                                                    onOpenContacts(
                                                        connection.integration.id,
                                                    )
                                                }
                                            >
                                                {t("contacts.title")}
                                            </SofaButton>
                                        )}
                                </div>
                            </div>
                        ))
                    )}
                </SofaCard>

                <SofaCard padding="md" className="poph-ch-adv__card">
                    <div className="poph-ch-adv__card-top">
                        <span className="poph-ch-adv__card-title">
                            {t("channels.siteName")}
                        </span>
                        <SofaStatusIndicator tone={sites.length > 0 ? "success" : "muted"}>
                            {sites.length > 0
                                ? t("channels.siteActive")
                                : t("channels.siteUnavailable")}
                        </SofaStatusIndicator>
                    </div>
                    <p className="poph-ch-adv__card-mono">
                        {sites[0] != null ? sites[0].integration.id : t("channels.technicalNoData")}
                    </p>
                    <p className="poph-ch-adv__card-line">
                        {sites[0] != null
                            ? `${sites[0].url || sites[0].integration.kind} · ${sites[0].agent?.name ?? t("channels.noAssistant")}`
                            : t("channels.siteUnavailableHint")}
                    </p>
                </SofaCard>

                <SofaCard padding="md" className="poph-ch-adv__card">
                    <div className="poph-ch-adv__card-top">
                        <span className="poph-ch-adv__card-title">{t("channels.technicalElementCard")}</span>
                        <SofaStatusIndicator tone={elementOn ? "success" : "muted"}>
                            {elementOn
                                ? t("channels.elementConnected")
                                : t("channels.elementDisconnected")}
                        </SofaStatusIndicator>
                    </div>
                    <p className="poph-ch-adv__card-mono">
                        {matrix === null
                            ? t("channels.technicalNoData")
                            : `matrix · ${matrix.connected === null ? "unknown" : matrix.connected ? "connected" : "disconnected"}`}
                    </p>
                    <p className="poph-ch-adv__card-line">
                        {t("channels.spacesCount", { count: spacesCount })}
                    </p>
                    <SofaButton variant="subtle" size="sm" onClick={onOpenElement}>
                        {t("channels.inspect")}
                    </SofaButton>
                </SofaCard>
            </div>

            {manifestError !== null && (
                <SofaErrorState
                    title={errorText(manifestError) ?? t("channels.noPlugin")}
                    retry={{
                        label: t("channels.retry"),
                        onClick: () => setManifestsTick((value) => value + 1),
                    }}
                />
            )}

            <SofaTable
                className="poph-ch-tech"
                label={t("channels.columnIntegration")}
                columns={columns}
                data={rows}
                getRowId={(row) => row.integration.id}
                empty={
                    <div className="poph-ch-tech__empty">
                        <h3>{t("channels.noIntegrations")}</h3>
                        <p>{t("channels.noIntegrationsBody")}</p>
                    </div>
                }
            />
        </>
    );
}

export function AdvancedChannelsSkeleton() {
    return (
        <div className="poph-ch-adv__cards" aria-hidden="true">
            {[0, 1, 2].map((key) => (
                <SofaCard key={key} padding="md" className="poph-ch-adv__card">
                    <div className="poph-ch-adv__skeleton-line" />
                    <div className="poph-ch-adv__skeleton-line poph-ch-adv__skeleton-line--short" />
                    <div className="poph-ch-adv__skeleton-line" />
                </SofaCard>
            ))}
        </div>
    );
}
