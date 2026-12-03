import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaDrawer,
    SofaField,
    SofaInput,
    SofaSelect,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import type { Org, OrgInList } from "../../api/client";
import {
    createOrg,
    getOrg,
    retentionDays,
    updateOrg,
    versionConflict,
    withRetention,
    type OrgChange,
} from "../../api/orgs";
import { useI18n } from "../../i18n";
import {
    chosenRetention,
    retentionChoice,
    type RetentionChoice,
} from "../company/companyData";

const NAME_LIMIT = 120;

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export type OrgDrawerProps = {
    open: boolean;
    org: OrgInList | null;
    advanced: boolean;
    onClose: () => void;
    onCreated: (org: Org) => void;
    onSaved: (org: Org) => void;
};

export function OrgDrawer({
    open,
    org,
    advanced,
    onClose,
    onCreated,
    onSaved,
}: OrgDrawerProps) {
    const { translate: t, formatDateTime } = useI18n();
    const [name, setName] = useState("");
    const [status, setStatus] = useState("active");
    const [choice, setChoice] = useState<RetentionChoice>("default");
    const [custom, setCustom] = useState("");
    const [version, setVersion] = useState(0);
    const [errorName, setErrorName] = useState<string | undefined>(undefined);
    const [errorRetention, setErrorRetention] = useState<string | undefined>(undefined);
    const [general, setGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (!open) return;
        setName(org?.name ?? "");
        setStatus(org?.status ?? "active");
        const saved = retentionChoice(org === null ? undefined : retentionDays(org));
        setChoice(saved.choice);
        setCustom(saved.custom);
        setVersion(org?.version ?? 0);
        setErrorName(undefined);
        setErrorRetention(undefined);
        setGeneral(null);
        setConflict(null);
        setBusy(false);
    }, [open, org]);

    const editing = org !== null;
    const days = chosenRetention(choice, custom);

    async function reload() {
        if (org === null) return;
        try {
            const fresh = await getOrg(org.id);
            setVersion(fresh.version);
            setConflict(null);
        } catch {
            setConflict(t("companies.conflictBody"));
        }
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        if (busy) return;
        const clean = name.trim();
        const foundName =
            clean === ""
                ? t("companies.nameRequired")
                : clean.length > NAME_LIMIT
                  ? t("companies.nameTooLong", { limit: NAME_LIMIT })
                  : undefined;
        const foundRetention =
            days === undefined ? t("companies.formRetentionInvalid") : undefined;
        setErrorName(foundName);
        setErrorRetention(foundRetention);
        if (foundName !== undefined || foundRetention !== undefined) return;
        setGeneral(null);
        setConflict(null);
        setBusy(true);
        try {
            if (org === null) {
                const created = await createOrg({ name: clean });
                onCreated(created);
                onClose();
                return;
            }
            const change: OrgChange = { name: clean, status };
            if (days !== undefined) {
                change.config = withRetention(
                    org.config as Record<string, unknown> | undefined,
                    days,
                );
            }
            const saved = await updateOrg(org.id, version, change);
            onSaved(saved);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                const versions = versionConflict(failure);
                if (versions?.current !== undefined) setVersion(versions.current);
                setConflict(
                    versions?.current === undefined
                        ? t("companies.conflictBody")
                        : `${t("companies.conflictBody")} v${versions.current}.`,
                );
                return;
            }
            setGeneral(
                failure instanceof ApiError ? failure.message : t("companies.saveFailed"),
            );
        } finally {
            setBusy(false);
        }
    }

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={editing ? t("companies.editTitle") : t("companies.newTitle")}
            description={
                editing
                    ? t("companies.editDescription", { name: org?.name ?? "" })
                    : t("companies.newDescription")
            }
            closeLabel={t("companies.close")}
            size="lg"
            className="poph-cos-drawer"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton variant="primary" loading={busy} onClick={() => void save()}>
                        {editing ? t("companies.save") : t("companies.createAndOpen")}
                    </SofaButton>
                </>
            }
        >
            <form className="poph-cos-form" onSubmit={(event) => void save(event)} noValidate>
                {conflict !== null && (
                    <SofaBanner
                        tone="warn"
                        title={t("companies.conflictTitle")}
                        action={
                            <SofaButton variant="secondary" size="sm" onClick={() => void reload()}>
                                {t("companies.reload")}
                            </SofaButton>
                        }
                    >
                        {conflict}
                    </SofaBanner>
                )}
                {general !== null && (
                    <SofaBanner tone="danger" title={t("companies.saveFailed")}>
                        {general}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("companies.formName")}
                    hint={t("companies.formNameHint")}
                    error={errorName}
                    required
                    htmlFor="poph-cos-nome"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={name}
                            autoComplete="off"
                            autoFocus
                            onChange={(event) => setName(event.target.value)}
                        />
                    )}
                </SofaField>

                {editing && (
                    <>
                        <SofaField
                            label={t("companies.formStatus")}
                            hint={t("companies.formStatusHint")}
                            htmlFor="poph-cos-situacao"
                        >
                            {(control) => (
                                <SofaSelect
                                    {...withoutDescribedBy(control)}
                                    value={status}
                                    onChange={(event) => setStatus(event.target.value)}
                                >
                                    <option value="active">{t("companies.statusActiveOne")}</option>
                                    <option value="inactive">{t("companies.statusInactiveOne")}</option>
                                    <option value="archived">{t("companies.statusArchivedOne")}</option>
                                </SofaSelect>
                            )}
                        </SofaField>

                        <SofaField
                            label={t("companies.formRetention")}
                            hint={t("companies.formRetentionHint")}
                            error={errorRetention}
                            htmlFor="poph-cos-retencao"
                        >
                            {(control) => (
                                <SofaSelect
                                    {...withoutDescribedBy(control)}
                                    value={choice}
                                    onChange={(event) =>
                                        setChoice(event.target.value as RetentionChoice)
                                    }
                                >
                                    <option value="default">{t("companies.retentionDefault")}</option>
                                    <option value="30">{t("companies.retentionDays", { days: 30 })}</option>
                                    <option value="60">{t("companies.retentionDays", { days: 60 })}</option>
                                    <option value="90">{t("companies.retentionDays", { days: 90 })}</option>
                                    <option value="forever">{t("companies.retentionNever")}</option>
                                    <option value="custom">{t("company.retentionCustom")}</option>
                                </SofaSelect>
                            )}
                        </SofaField>

                        {choice === "custom" && (
                            <SofaField
                                label={t("company.retentionDaysLabel")}
                                hint={t("company.retentionDaysHint")}
                                error={errorRetention}
                                htmlFor="poph-cos-retencao-dias"
                            >
                                {(control) => (
                                    <SofaInput
                                        {...withoutDescribedBy(control)}
                                        inputMode="numeric"
                                        value={custom}
                                        onChange={(event) => setCustom(event.target.value)}
                                    />
                                )}
                            </SofaField>
                        )}
                    </>
                )}

                {advanced && org !== null && (
                    <section className="poph-cos-drawer__section">
                        <h3 className="poph-cos-drawer__title">
                            {t("companies.technicalTitle")}
                        </h3>
                        <dl className="poph-cos-ids">
                            <div>
                                <dt>{t("companies.technicalSlug")}</dt>
                                <dd>{org?.slug ?? "—"}</dd>
                            </div>
                            <div>
                                <dt>{t("companies.technicalId")}</dt>
                                <dd>{org?.id ?? "—"}</dd>
                            </div>
                            <div>
                                <dt>{t("companies.technicalVersion")}</dt>
                                <dd>v{version}</dd>
                            </div>
                            <div>
                                <dt>{t("companies.technicalRetention")}</dt>
                                <dd>
                                    {org === null || retentionDays(org) === undefined
                                        ? t("companies.retentionDefault")
                                        : retentionDays(org)}
                                </dd>
                            </div>
                            {org?.created_at !== undefined && (
                                <div>
                                    <dt>{t("companies.technicalCreated")}</dt>
                                    <dd>{formatDateTime(org.created_at)}</dd>
                                </div>
                            )}
                            {org?.updated_at !== undefined && (
                                <div>
                                    <dt>{t("companies.technicalUpdated")}</dt>
                                    <dd>{formatDateTime(org.updated_at)}</dd>
                                </div>
                            )}
                            {org?.["instancia"] !== undefined && org?.["instancia"] !== null && (
                                <div>
                                    <dt>{t("companies.technicalInstance")}</dt>
                                    <dd>{org["instancia"]}</dd>
                                </div>
                            )}
                        </dl>
                    </section>
                )}
            </form>
        </SofaDrawer>
    );
}
