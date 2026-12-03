import { useCallback, useEffect, useState } from "react";
import {
    IconCopy,
    IconDownload,
    IconPlus,
    IconRefresh,
    SofaBanner,
    SofaButton,
    SofaConfirmDialog,
    SofaDrawer,
    SofaEmptyState,
    SofaErrorState,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSkeleton,
    SofaStatusIndicator,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { Org } from "../../api/client";
import {
    createToken,
    listTokens,
    revokeToken,
    type AccessToken,
    type CreatedAccessToken,
} from "../../api/tokens";
import { translate, useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { shortId } from "../team/teamData";

const LABEL_LIMIT = 80;

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function useIsMobile(): boolean {
    const supported =
        typeof window !== "undefined" && typeof window.matchMedia === "function";
    const [mobile, setMobile] = useState(
        () => supported && window.matchMedia("(max-width: 780px)").matches,
    );
    useEffect(() => {
        if (!supported) return;
        const query = window.matchMedia("(max-width: 780px)");
        const sync = () => setMobile(query.matches);
        sync();
        query.addEventListener("change", sync);
        return () => query.removeEventListener("change", sync);
    }, [supported]);
    return mobile;
}

function downloadToken(label: string, value: string) {
    const note = translate("company.tokenDownloadNote");
    const text = `${label}\n\n${value}\n\n${note}\n`;
    const blob = new Blob([text], { type: "text/plain;charset=utf-8" });
    const url = URL.createObjectURL(blob);
    const anchor = document.createElement("a");
    anchor.href = url;
    anchor.download = `key-${label.replace(/[^\p{L}\p{N}-]+/gu, "-").toLowerCase()}.txt`;
    anchor.rel = "noopener";
    document.body.appendChild(anchor);
    anchor.click();
    anchor.remove();
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export type CompanyAccessTabProps = {
    org: Org;
    advanced: boolean;
};

export function CompanyAccessTab({ org, advanced }: CompanyAccessTabProps) {
    const { translate: t, formatDateTime } = useI18n();
    const { session } = useSession();
    const mobile = useIsMobile();
    const canManage = session?.scope === "global";

    const [tokens, setTokens] = useState<AccessToken[] | null>(null);
    const [loading, setLoading] = useState(true);
    const [error, setError] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const [createOpen, setCreateOpen] = useState(false);
    const [label, setLabel] = useState("");
    const [labelError, setLabelError] = useState<string | undefined>(undefined);
    const [createError, setCreateError] = useState<string | null>(null);
    const [creating, setCreating] = useState(false);
    const [created, setCreated] = useState<CreatedAccessToken | null>(null);
    const [revokeTarget, setRevokeTarget] = useState<AccessToken | null>(null);
    const [revoking, setRevoking] = useState(false);

    const load = useCallback(async () => {
        setLoading(true);
        setError(null);
        try {
            setTokens(await listTokens(org.id));
        } catch (failure) {
            setTokens(null);
            setError(
                failure instanceof ApiError ? failure.message : t("company.accessLoadErrorBody"),
            );
        } finally {
            setLoading(false);
        }
    }, [org.id, t]);

    useEffect(() => {
        void load();
    }, [load]);

    function openCreate() {
        setLabel("");
        setLabelError(undefined);
        setCreateError(null);
        setCreateOpen(true);
    }

    async function create() {
        if (creating) return;
        const clean = label.trim();
        if (clean === "") {
            setLabelError(t("company.accessCreateNameRequired"));
            return;
        }
        if (clean.length > LABEL_LIMIT) {
            setLabelError(t("company.accessCreateNameTooLong", { limit: LABEL_LIMIT }));
            return;
        }
        setLabelError(undefined);
        setCreateError(null);
        setCreating(true);
        try {
            const result = await createToken(org.id, clean);
            setTokens((current) => (current === null ? [result.token] : [result.token, ...current]));
            setCreateOpen(false);
            setCreated(result);
        } catch (failure) {
            setCreateError(
                failure instanceof ApiError ? failure.message : t("company.accessCreateFailed"),
            );
        } finally {
            setCreating(false);
        }
    }

    async function revoke() {
        if (revokeTarget === null || revoking) return;
        setRevoking(true);
        try {
            await revokeToken(org.id, revokeTarget.id);
            setRevokeTarget(null);
            setNotice(t("company.accessRevoked"));
            await load();
        } catch (failure) {
            setNotice(
                failure instanceof ApiError ? failure.message : t("company.accessRevokeFailed"),
            );
        } finally {
            setRevoking(false);
        }
    }

    const copyKey = async () => {
        if (created === null) return;
        try {
            if (navigator.clipboard?.writeText === undefined) throw new Error("clipboard");
            await navigator.clipboard.writeText(created.value);
            setNotice(t("company.accessKeyCopied"));
        } catch {
            setNotice(t("company.copyFailed"));
        }
    };

    const tokenCount = (tokens ?? []).length;

    return (
        <div className="poph-co-stack">
            {notice !== null && (
                <SofaBanner
                    tone="success"
                    className="poph-co-notice"
                    title={notice}
                    dismissLabel={t("company.dismiss")}
                    onDismiss={() => setNotice(null)}
                />
            )}
            {!canManage && (
                <SofaBanner tone="info" className="poph-co-notice">
                    {t("company.accessForbidden")}
                </SofaBanner>
            )}

            <section className="poph-co-panel" aria-labelledby="poph-co-chaves">
                <div className="poph-co-panel__head">
                    <div>
                        <h2 id="poph-co-chaves" className="poph-co-panel__title">
                            {t("company.accessTitle")}
                        </h2>
                        <p className="poph-co-muted poph-co-panel__subtitle">
                            {t("company.accessBody")}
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
                            {t("company.accessRefresh")}
                        </SofaButton>
                        {canManage && (
                            <SofaButton
                                variant="primary"
                                size="sm"
                                icon={<IconPlus size={14} aria-hidden="true" />}
                                onClick={openCreate}
                            >
                                {t("company.accessNew")}
                            </SofaButton>
                        )}
                    </div>
                </div>

                {loading && tokens === null ? (
                    <div className="poph-co-access__skeleton" aria-busy="true" aria-label={t("company.accessLoading")}>
                        <SofaSkeleton lines={4} />
                    </div>
                ) : error !== null && tokens === null ? (
                    <SofaErrorState
                        title={t("company.accessLoadErrorTitle")}
                        description={error}
                        retry={{ label: t("company.retry"), onClick: () => void load() }}
                    />
                ) : tokens !== null && tokens.length === 0 ? (
                    <SofaEmptyState
                        icon={<IconPlus size={22} aria-hidden="true" />}
                        title={t("company.accessEmptyTitle")}
                        description={t("company.accessEmptyBody")}
                        action={
                            canManage ? (
                                <SofaButton variant="primary" onClick={openCreate}>
                                    {t("company.accessNew")}
                                </SofaButton>
                            ) : undefined
                        }
                    />
                ) : (
                    <>
                        <div className="poph-co-access__count">
                            {t(
                                tokenCount === 1
                                    ? "company.accessCountOne"
                                    : "company.accessCountMany",
                                { count: tokenCount },
                            )}
                        </div>
                        {mobile ? (
                            <div className="poph-co-access-cards">
                                {(tokens ?? []).map((token) => {
                                    const revoked = token.status !== "active";
                                    return (
                                        <article key={token.id} className="poph-co-access-card">
                                            <div className="poph-co-access-card__top">
                                                <span className="poph-co-table__label">
                                                    {token.label}
                                                </span>
                                                <SofaStatusIndicator
                                                    tone={revoked ? "muted" : "success"}
                                                >
                                                    {revoked
                                                        ? t("company.accessStatusRevoked")
                                                        : t("company.accessStatusActive")}
                                                </SofaStatusIndicator>
                                            </div>
                                            <div className="poph-co-access-card__meta">
                                                <span>
                                                    {token.org_id === null
                                                        ? t("company.accessScopeGlobal")
                                                        : t("company.accessScopeOrg")}
                                                </span>
                                                <span>
                                                    {formatDateTime(token.created_at)}
                                                </span>
                                            </div>
                                            {revoked && token.revoked_at !== null && (
                                                <span className="poph-co-muted">
                                                    {t("company.accessRevokedAt", {
                                                        date: formatDateTime(token.revoked_at),
                                                    })}
                                                </span>
                                            )}
                                            {advanced && (
                                                <span className="poph-co-mono" title={token.id}>
                                                    {shortId(token.id)}
                                                </span>
                                            )}
                                            {canManage && !revoked && (
                                                <div className="poph-co-access-card__actions">
                                                    <SofaButton
                                                        variant="secondary"
                                                        size="sm"
                                                        onClick={() => setRevokeTarget(token)}
                                                    >
                                                        {t("company.accessRevoke")}
                                                    </SofaButton>
                                                </div>
                                            )}
                                        </article>
                                    );
                                })}
                            </div>
                        ) : (
                        <div className="poph-co-table-wrap">
                            <table className="poph-co-table" aria-label={t("company.accessTitle")}>
                                <thead>
                                    <tr>
                                        <th scope="col">{t("company.accessColumnLabel")}</th>
                                        <th scope="col">{t("company.accessColumnScope")}</th>
                                        {advanced && (
                                            <th scope="col">{t("company.technicalId")}</th>
                                        )}
                                        <th scope="col">{t("company.accessColumnCreated")}</th>
                                        <th scope="col">{t("company.accessColumnStatus")}</th>
                                        <th scope="col" className="poph-co-table__actions-head">
                                            {t("company.accessColumnActions")}
                                        </th>
                                    </tr>
                                </thead>
                                <tbody>
                                    {(tokens ?? []).map((token) => {
                                        const revoked = token.status !== "active";
                                        return (
                                            <tr key={token.id} className={revoked ? "poph-co-table__row--muted" : ""}>
                                                <td>
                                                    <span className="poph-co-table__label">
                                                        {token.label}
                                                    </span>
                                                    {revoked && token.revoked_at !== null && (
                                                        <span className="poph-co-muted">
                                                            {t("company.accessRevokedAt", {
                                                                date: formatDateTime(token.revoked_at),
                                                            })}
                                                        </span>
                                                    )}
                                                </td>
                                                <td>
                                                    <span className="poph-co-scope">
                                                        {token.org_id === null
                                                            ? t("company.accessScopeGlobal")
                                                            : t("company.accessScopeOrg")}
                                                    </span>
                                                </td>
                                                {advanced && (
                                                    <td>
                                                        <span className="poph-co-mono" title={token.id}>
                                                            {shortId(token.id)}
                                                        </span>
                                                    </td>
                                                )}
                                                <td>
                                                    <span className="poph-co-muted">
                                                        {formatDateTime(token.created_at)}
                                                    </span>
                                                </td>
                                                <td>
                                                    <SofaStatusIndicator
                                                        tone={revoked ? "muted" : "success"}
                                                    >
                                                        {revoked
                                                            ? t("company.accessStatusRevoked")
                                                            : t("company.accessStatusActive")}
                                                    </SofaStatusIndicator>
                                                </td>
                                                <td className="poph-co-table__actions">
                                                    {canManage && !revoked && (
                                                        <SofaButton
                                                            variant="subtle"
                                                            size="sm"
                                                            onClick={() => setRevokeTarget(token)}
                                                        >
                                                            {t("company.accessRevoke")}
                                                        </SofaButton>
                                                    )}
                                                </td>
                                            </tr>
                                        );
                                    })}
                                </tbody>
                            </table>
                        </div>
                        )}
                    </>
                )}
            </section>

            <SofaDrawer
                open={createOpen}
                onOpenChange={(open) => {
                    if (!open && !creating) setCreateOpen(false);
                }}
                title={t("company.accessCreateTitle")}
                description={t("company.accessCreateBody")}
                closeLabel={t("company.accessClose")}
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
                        <SofaButton variant="primary" loading={creating} onClick={() => void create()}>
                            {t("company.accessCreateAction")}
                        </SofaButton>
                    </>
                }
            >
                <div className="poph-co-form">
                    {createError !== null && (
                        <SofaBanner tone="danger" title={t("company.accessCreateFailed")}>
                            {createError}
                        </SofaBanner>
                    )}
                    <SofaField
                        label={t("company.accessCreateName")}
                        hint={t("company.accessCreateNameHint")}
                        error={labelError}
                        required
                        htmlFor="poph-co-chave-nome"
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
                </div>
            </SofaDrawer>

            <SofaModal
                open={created !== null}
                onOpenChange={(open) => {
                    if (!open) setCreated(null);
                }}
                title={t("company.accessCreatedTitle")}
                description={t("company.accessCreatedBody")}
                closeLabel={t("company.accessClose")}
                size="md"
                footer={
                    <SofaButton variant="primary" onClick={() => setCreated(null)}>
                        {t("company.accessClose")}
                    </SofaButton>
                }
            >
                {created !== null && (
                    <div className="poph-co-key">
                        <p className="poph-co-key__label">{created.token.label}</p>
                        <div className="poph-co-key__value">
                            <code>{created.value}</code>
                        </div>
                        <div className="poph-co-key__actions">
                            <SofaButton
                                variant="secondary"
                                icon={<IconCopy size={14} aria-hidden="true" />}
                                onClick={() => void copyKey()}
                            >
                                {t("company.accessCopyKey")}
                            </SofaButton>
                            <SofaButton
                                variant="subtle"
                                icon={<IconDownload size={14} aria-hidden="true" />}
                                onClick={() => downloadToken(created.token.label, created.value)}
                            >
                                {t("company.accessDownloadKey")}
                            </SofaButton>
                        </div>
                    </div>
                )}
            </SofaModal>

            <SofaConfirmDialog
                open={revokeTarget !== null}
                onOpenChange={(open) => {
                    if (!open && !revoking) setRevokeTarget(null);
                }}
                title={t("company.accessRevokeTitle")}
                description={t("company.accessRevokeBody", {
                    name: revokeTarget?.label ?? "",
                })}
                confirmLabel={t("company.accessRevokeConfirm")}
                cancelLabel={t("common.cancel")}
                closeLabel={t("company.accessClose")}
                tone="danger"
                loading={revoking}
                onConfirm={() => void revoke()}
            />
        </div>
    );
}
