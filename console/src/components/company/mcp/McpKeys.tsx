import { useCallback, useEffect, useState } from "react";
import {
    IconCopy,
    IconKey,
    IconPlus,
    IconRefresh,
    SofaBanner,
    SofaButton,
    SofaConfirmDialog,
    SofaEmptyState,
    SofaErrorState,
    SofaField,
    SofaInput,
    SofaModal,
    SofaRadio,
    SofaSelect,
    SofaSkeleton,
    SofaStatusIndicator,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import {
    createToken,
    listTokens,
    revokeToken,
    type AccessToken,
    type CreatedAccessToken,
} from "../../../api/tokens";
import { useI18n } from "../../../i18n";
import type { TranslationKey } from "../../../i18n/catalog";
import {
    MCP_CLIENTS,
    MCP_CLIENT_LABEL,
    mcpSetupText,
    type McpClient,
    type McpCopyHandler,
} from "./mcpSnippets";

const LABEL_LIMIT = 80;

type McpKeyLevel = "read" | "write" | "admin";

const KEY_LEVELS: readonly McpKeyLevel[] = ["read", "write", "admin"];

const LEVEL_LABEL: Record<McpKeyLevel, TranslationKey> = {
    read: "company.mcpLevelRead",
    write: "company.mcpLevelWrite",
    admin: "company.mcpLevelAdmin",
};

const LEVEL_DESCRIPTION: Record<McpKeyLevel, TranslationKey> = {
    read: "company.mcpLevelReadDesc",
    write: "company.mcpLevelWriteDesc",
    admin: "company.mcpLevelAdminDesc",
};

export type McpKeysProps = {
    orgId: string;
    canManage: boolean;
    endpointUrl: string;
    narrow: boolean;
    onCopy: McpCopyHandler;
    onNotice: (message: string, tone: "success" | "danger") => void;
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function levelOf(token: AccessToken): string {
    const value = token.access_level ?? "admin";
    return value === "" ? "admin" : value;
}

function levelLabel(t: (key: TranslationKey) => string, level: string): string {
    if (level === "read" || level === "write" || level === "admin") {
        return t(LEVEL_LABEL[level]);
    }
    return level;
}

export function McpKeys({
    orgId,
    canManage,
    endpointUrl,
    narrow,
    onCopy,
    onNotice,
}: McpKeysProps) {
    const { translate: t, formatDateTime } = useI18n();
    const [tokens, setTokens] = useState<AccessToken[] | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [createOpen, setCreateOpen] = useState(false);
    const [label, setLabel] = useState("");
    const [labelError, setLabelError] = useState<string | undefined>(undefined);
    const [level, setLevel] = useState<McpKeyLevel>("read");
    const [createError, setCreateError] = useState<string | null>(null);
    const [creating, setCreating] = useState(false);
    const [created, setCreated] = useState<CreatedAccessToken | null>(null);
    const [revealClient, setRevealClient] = useState<McpClient>("claude-code");
    const [revokeTarget, setRevokeTarget] = useState<AccessToken | null>(null);
    const [revoking, setRevoking] = useState(false);

    const load = useCallback(async () => {
        setLoading(true);
        setError(null);
        try {
            setTokens(await listTokens(orgId, "mcp"));
        } catch (failure) {
            setTokens(null);
            setError(
                failure instanceof ApiError
                    ? failure.message
                    : t("company.mcpKeysErrorBody"),
            );
        } finally {
            setLoading(false);
        }
    }, [orgId, t]);

    useEffect(() => {
        setTokens(null);
        void load();
    }, [load]);

    function openCreate() {
        setLabel("");
        setLabelError(undefined);
        setLevel("read");
        setCreateError(null);
        setCreateOpen(true);
    }

    async function create() {
        if (creating) return;
        const clean = label.trim();
        if (clean === "") {
            setLabelError(t("company.mcpKeysCreateNameRequired"));
            return;
        }
        if (clean.length > LABEL_LIMIT) {
            setLabelError(t("company.mcpKeysCreateNameTooLong", { limit: LABEL_LIMIT }));
            return;
        }
        setLabelError(undefined);
        setCreateError(null);
        setCreating(true);
        try {
            const result = await createToken(orgId, clean, {
                accessLevel: level,
                audience: "mcp",
            });
            setTokens((current) =>
                current === null ? [result.token] : [result.token, ...current],
            );
            setCreateOpen(false);
            setRevealClient("claude-code");
            setCreated(result);
        } catch (failure) {
            setCreateError(
                failure instanceof ApiError
                    ? failure.message
                    : t("company.mcpKeysCreateFailed"),
            );
        } finally {
            setCreating(false);
        }
    }

    function closeCreated() {
        setCreated(null);
        setRevealClient("claude-code");
    }

    async function revoke() {
        if (revokeTarget === null || revoking) return;
        setRevoking(true);
        try {
            await revokeToken(orgId, revokeTarget.id);
            setRevokeTarget(null);
            onNotice(t("company.mcpKeysRevoked"), "success");
            await load();
        } catch (failure) {
            setRevokeTarget(null);
            onNotice(
                failure instanceof ApiError
                    ? failure.message
                    : t("company.mcpKeysRevokeFailed"),
                "danger",
            );
            await load();
        } finally {
            setRevoking(false);
        }
    }

    const count = (tokens ?? []).length;
    const countLabel = t(
        count === 1 ? "company.accessCountOne" : "company.accessCountMany",
        { count },
    );

    return (
        <section className="poph-co-panel poph-mcp-panel" aria-labelledby="poph-mcp-keys">
            <div className="poph-co-panel__head">
                <div>
                    <h2 id="poph-mcp-keys" className="poph-co-panel__title">
                        {t("company.mcpKeysTitle")}
                    </h2>
                    <p className="poph-co-muted poph-co-panel__subtitle">
                        {t("company.mcpKeysBody")}
                    </p>
                </div>
                <div className="poph-co-panel__actions">
                    <SofaButton
                        variant="subtle"
                        size="sm"
                        icon={<IconRefresh size={14} aria-hidden="true" />}
                        loading={loading}
                        onClick={() => void load()}
                    >
                        {t("company.mcpKeysRefresh")}
                    </SofaButton>
                    {canManage && (
                        <SofaButton
                            variant="primary"
                            size="sm"
                            icon={<IconPlus size={14} aria-hidden="true" />}
                            onClick={openCreate}
                        >
                            {t("company.mcpKeysNew")}
                        </SofaButton>
                    )}
                </div>
            </div>

            {loading && tokens === null ? (
                <div
                    className="poph-co-access__skeleton"
                    aria-busy="true"
                    aria-label={t("company.mcpKeysLoading")}
                >
                    <SofaSkeleton lines={4} />
                </div>
            ) : error !== null && tokens === null ? (
                <SofaErrorState
                    title={t("company.mcpKeysErrorTitle")}
                    description={error}
                    retry={{ label: t("company.retry"), onClick: () => void load() }}
                />
            ) : tokens !== null && tokens.length === 0 ? (
                <SofaEmptyState
                    icon={<IconKey size={22} aria-hidden="true" />}
                    title={t("company.mcpKeysEmptyTitle")}
                    description={t("company.mcpKeysEmptyBody")}
                    action={
                        canManage ? (
                            <SofaButton variant="primary" onClick={openCreate}>
                                {t("company.mcpKeysNew")}
                            </SofaButton>
                        ) : undefined
                    }
                />
            ) : (
                <>
                    <div className="poph-co-access__count">{countLabel}</div>
                    {narrow ? (
                        <div className="poph-co-access-cards">
                            {(tokens ?? []).map((token) => {
                                const revoked = token.status !== "active";
                                const tokenLevel = levelOf(token);
                                return (
                                    <article
                                        key={token.id}
                                        className="poph-co-access-card"
                                        data-key-id={token.id}
                                    >
                                        <div className="poph-co-access-card__top">
                                            <span className="poph-co-table__label">
                                                {token.label}
                                            </span>
                                            <SofaStatusIndicator
                                                tone={revoked ? "muted" : "success"}
                                            >
                                                {revoked
                                                    ? t("company.mcpKeysStatusRevoked")
                                                    : t("company.mcpKeysStatusActive")}
                                            </SofaStatusIndicator>
                                        </div>
                                        <div className="poph-co-access-card__meta">
                                            <span className="poph-co-scope">
                                                {levelLabel(t, tokenLevel)}
                                            </span>
                                            <span>{formatDateTime(token.created_at)}</span>
                                        </div>
                                        {revoked && token.revoked_at !== null && (
                                            <span className="poph-co-muted">
                                                {t("company.mcpKeysRevokedAt", {
                                                    date: formatDateTime(token.revoked_at),
                                                })}
                                            </span>
                                        )}
                                        {canManage && !revoked && (
                                            <div className="poph-co-access-card__actions">
                                                <SofaButton
                                                    variant="secondary"
                                                    size="sm"
                                                    onClick={() => setRevokeTarget(token)}
                                                >
                                                    {t("company.mcpKeysRevoke")}
                                                </SofaButton>
                                            </div>
                                        )}
                                    </article>
                                );
                            })}
                        </div>
                    ) : (
                        <>
                            <div className="poph-co-table-wrap">
                                <table
                                    className="poph-co-table"
                                    aria-label={t("company.mcpKeysTitle")}
                                >
                                    <thead>
                                        <tr>
                                            <th scope="col">
                                                {t("company.mcpKeysColumnLabel")}
                                            </th>
                                            <th scope="col">
                                                {t("company.mcpKeysColumnLevel")}
                                            </th>
                                            <th scope="col">
                                                {t("company.mcpKeysColumnCreated")}
                                            </th>
                                            <th scope="col">
                                                {t("company.mcpKeysColumnStatus")}
                                            </th>
                                            <th
                                                scope="col"
                                                className="poph-co-table__actions-head"
                                            >
                                                {t("company.mcpKeysColumnActions")}
                                            </th>
                                        </tr>
                                    </thead>
                                    <tbody>
                                        {(tokens ?? []).map((token) => {
                                            const revoked = token.status !== "active";
                                            const tokenLevel = levelOf(token);
                                            return (
                                                <tr
                                                    key={token.id}
                                                    className={
                                                        revoked ? "poph-co-table__row--muted" : ""
                                                    }
                                                >
                                                    <td>
                                                        <span className="poph-co-table__label">
                                                            {token.label}
                                                        </span>
                                                        {revoked &&
                                                            token.revoked_at !== null && (
                                                                <span className="poph-co-muted">
                                                                    {t(
                                                                        "company.mcpKeysRevokedAt",
                                                                        {
                                                                            date: formatDateTime(
                                                                                token.revoked_at,
                                                                            ),
                                                                        },
                                                                    )}
                                                                </span>
                                                            )}
                                                    </td>
                                                    <td>
                                                        <span className="poph-co-scope">
                                                            {levelLabel(t, tokenLevel)}
                                                        </span>
                                                    </td>
                                                    <td>
                                                        <span className="poph-co-muted">
                                                            {formatDateTime(token.created_at)}
                                                        </span>
                                                    </td>
                                                    <td>
                                                        <SofaStatusIndicator
                                                            tone={
                                                                revoked ? "muted" : "success"
                                                            }
                                                        >
                                                            {revoked
                                                                ? t("company.mcpKeysStatusRevoked")
                                                                : t("company.mcpKeysStatusActive")}
                                                        </SofaStatusIndicator>
                                                    </td>
                                                    <td className="poph-co-table__actions">
                                                        {canManage && !revoked && (
                                                            <SofaButton
                                                                variant="subtle"
                                                                size="sm"
                                                                onClick={() =>
                                                                    setRevokeTarget(token)
                                                                }
                                                            >
                                                                {t("company.mcpKeysRevoke")}
                                                            </SofaButton>
                                                        )}
                                                    </td>
                                                </tr>
                                            );
                                        })}
                                    </tbody>
                                </table>
                            </div>
                        </>
                    )}
                </>
            )}

            <SofaModal
                open={createOpen}
                onOpenChange={(open) => {
                    if (!open && !creating) setCreateOpen(false);
                }}
                title={t("company.mcpKeysCreateTitle")}
                description={t("company.mcpKeysCreateBody")}
                closeLabel={t("company.mcpClose")}
                size="md"
                footer={
                    <>
                        <SofaButton
                            variant="secondary"
                            disabled={creating}
                            onClick={() => setCreateOpen(false)}
                        >
                            {t("common.cancel")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            loading={creating}
                            onClick={() => void create()}
                        >
                            {t("company.mcpKeysCreateAction")}
                        </SofaButton>
                    </>
                }
            >
                <div className="poph-co-form">
                    {createError !== null && (
                        <SofaBanner
                            tone="danger"
                            title={t("company.mcpKeysCreateFailed")}
                        >
                            {createError}
                        </SofaBanner>
                    )}
                    <SofaField
                        label={t("company.mcpKeysCreateName")}
                        hint={t("company.mcpKeysCreateNameHint")}
                        error={labelError}
                        required
                        htmlFor="poph-mcp-key-name"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={label}
                                autoComplete="off"
                                autoFocus
                                onChange={(event) => setLabel(event.target.value)}
                            />
                        )}
                    </SofaField>
                    <fieldset className="poph-mcp-levels">
                        <legend className="poph-mcp-levels__legend">
                            {t("company.mcpKeysCreateLevel")}
                        </legend>
                        <div className="poph-mcp-levels__options">
                            {KEY_LEVELS.map((value) => (
                                <SofaRadio
                                    key={value}
                                    name="poph-mcp-key-level"
                                    value={value}
                                    label={t(LEVEL_LABEL[value])}
                                    description={t(LEVEL_DESCRIPTION[value])}
                                    checked={level === value}
                                    disabled={creating}
                                    onChange={() => setLevel(value)}
                                />
                            ))}
                        </div>
                    </fieldset>
                </div>
            </SofaModal>

            <SofaModal
                open={created !== null}
                onOpenChange={(open) => {
                    if (!open) closeCreated();
                }}
                title={t("company.mcpKeysCreatedTitle")}
                description={t("company.mcpKeysCreatedBody")}
                closeLabel={t("company.mcpClose")}
                size="md"
                footer={
                    <SofaButton variant="primary" onClick={closeCreated}>
                        {t("company.mcpKeysIStoredIt")}
                    </SofaButton>
                }
            >
                {created !== null && (
                    <div className="poph-co-key poph-mcp-reveal">
                        <p className="poph-co-key__label">{created.token.label}</p>
                        <div className="poph-co-key__value">
                            <code>{created.value}</code>
                        </div>
                        <p className="poph-co-muted">
                            {t("company.mcpKeysCreatedWarning")}
                        </p>
                        <div className="poph-co-key__actions">
                            <SofaButton
                                variant="secondary"
                                icon={<IconCopy size={14} aria-hidden="true" />}
                                onClick={() =>
                                    onCopy(created.value, "company.mcpKeysKeyCopied")
                                }
                            >
                                {t("company.mcpKeysCopyKey")}
                            </SofaButton>
                        </div>
                        {endpointUrl !== "" && (
                            <div className="poph-mcp-reveal__setup">
                                <SofaField
                                    label={t("company.mcpKeysCopyWithKeyClient")}
                                    htmlFor="poph-mcp-reveal-client"
                                >
                                    {(control) => (
                                        <SofaSelect
                                            {...withoutDescribedBy(control)}
                                            value={revealClient}
                                            onChange={(event) =>
                                                setRevealClient(
                                                    event.target.value as McpClient,
                                                )
                                            }
                                        >
                                            {MCP_CLIENTS.map((client) => (
                                                <option key={client} value={client}>
                                                    {t(MCP_CLIENT_LABEL[client])}
                                                </option>
                                            ))}
                                        </SofaSelect>
                                    )}
                                </SofaField>
                                <SofaButton
                                    variant="secondary"
                                    icon={<IconCopy size={14} aria-hidden="true" />}
                                    onClick={() =>
                                        onCopy(
                                            mcpSetupText(
                                                revealClient,
                                                endpointUrl,
                                                created.value,
                                            ),
                                            "company.mcpKeysSetupCopied",
                                        )
                                    }
                                >
                                    {t("company.mcpKeysCopyWithKey")}
                                </SofaButton>
                            </div>
                        )}
                    </div>
                )}
            </SofaModal>

            <SofaConfirmDialog
                open={revokeTarget !== null}
                onOpenChange={(open) => {
                    if (!open && !revoking) setRevokeTarget(null);
                }}
                title={t("company.mcpKeysRevokeTitle")}
                description={t("company.mcpKeysRevokeBody", {
                    name: revokeTarget?.label ?? "",
                })}
                confirmLabel={t("company.mcpKeysRevokeConfirm")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("company.mcpClose")}
                tone="danger"
                loading={revoking}
                onConfirm={() => void revoke()}
            />
        </section>
    );
}
