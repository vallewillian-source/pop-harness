import { useEffect, useMemo, useState } from "react";
import {
    IconCheck,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaCheckbox,
    SofaDrawer,
    SofaSwitch,
    SofaTag,
} from "@sofacoding/sofa-ui";
import { linkMatrixSpace, updateMatrixModule } from "../../api/matrix";
import type { Departamento } from "../../api/structure";
import type { Espaco, MatrixState } from "../../api/matrix";
import { useI18n } from "../../i18n";
import { activeDepartments } from "./channelData";

export type ElementDrawerProps = {
    open: boolean;
    orgId: string;
    state: MatrixState | null;
    spaces: Espaco[];
    departments: Departamento[];
    onOpenChange: (open: boolean) => void;
    onSaved: (state: MatrixState) => void;
    onOpenAdvanced: () => void;
};

export function ElementDrawer({
    open,
    orgId,
    state,
    spaces,
    departments,
    onOpenChange,
    onSaved,
    onOpenAdvanced,
}: ElementDrawerProps) {
    const { translate: t } = useI18n();
    const [enabled, setEnabled] = useState(false);
    const [autoSpaces, setAutoSpaces] = useState(true);
    const [saving, setSaving] = useState(false);
    const [notice, setNotice] = useState("");
    const [error, setError] = useState("");

    useEffect(() => {
        if (!open) return;
        setEnabled(state?.enabled === true);
        setAutoSpaces(true);
        setNotice("");
        setError("");
    }, [open, state]);

    const active = useMemo(() => activeDepartments(departments), [departments]);

    const save = async () => {
        if (state === null || saving) return;
        setSaving(true);
        setError("");
        setNotice("");
        try {
            const updated = await updateMatrixModule(orgId, enabled, state.updated_at);
            onSaved(updated);
            let failed = 0;
            if (enabled && autoSpaces) {
                const linked = new Set(spaces.map((space) => space.department_id));
                for (const department of active) {
                    if (linked.has(department.id)) continue;
                    try {
                        await linkMatrixSpace(orgId, { department_id: department.id });
                    } catch {
                        failed += 1;
                    }
                }
            }
            setNotice(
                enabled ? t("element.drawerActivated") : t("element.drawerDeactivated"),
            );
            if (failed > 0) {
                setError(t("element.spacesFailed", { count: failed }));
            }
        } catch (failure) {
            setError(
                failure instanceof Error && failure.message
                    ? failure.message
                    : t("element.toggleError"),
            );
        } finally {
            setSaving(false);
        }
    };

    return (
        <SofaDrawer
            open={open}
            onOpenChange={onOpenChange}
            title={t("element.drawerTitle")}
            description={t("element.drawerDescription")}
            closeLabel={t("element.linkClose")}
            size="lg"
            footer={
                <>
                    <SofaButton variant="subtle" onClick={() => onOpenChange(false)}>
                        {t("element.drawerCancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={saving}
                        disabled={state === null}
                        icon={enabled ? <IconCheck size={14} aria-hidden="true" /> : undefined}
                        onClick={() => void save()}
                    >
                        {enabled ? t("element.drawerSave") : t("element.drawerActivate")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-ch-drawer">
                {notice !== "" && <SofaBanner tone="success" title={notice} />}
                {error !== "" && (
                    <SofaBanner tone="danger" title={t("element.toggleError")}>
                        {error}
                    </SofaBanner>
                )}
                <SofaSwitch
                    label={t("element.drawerEnable")}
                    description={t("element.drawerEnableHint")}
                    checked={enabled}
                    onChange={(event) => setEnabled(event.target.checked)}
                />
                <SofaCheckbox
                    label={t("element.drawerAutoSpaces")}
                    description={t("element.drawerAutoSpacesHint", {
                        sectors:
                            active.length > 0
                                ? active.map((department) => department.name).join(", ")
                                : t("element.noDepartmentsTitle"),
                    })}
                    checked={autoSpaces}
                    disabled={!enabled}
                    onChange={(event) => setAutoSpaces(event.target.checked)}
                />
                <SofaCard padding="md" className="poph-ch-drawer__spaces">
                    <h3 className="poph-ch-drawer__card-title">
                        {t("element.drawerSpacesTitle")}
                    </h3>
                    {active.length === 0 ? (
                        <p className="poph-ch-drawer__card-text">
                            {t("element.noDepartmentsText")}
                        </p>
                    ) : (
                        active.map((department) => (
                            <div key={department.id} className="poph-ch-drawer__space-row">
                                <span>{department.name}</span>
                                <SofaTag tier="default">{t("element.drawerTagAuto")}</SofaTag>
                            </div>
                        ))
                    )}
                </SofaCard>
                <SofaBanner tone="info" title={t("element.drawerInfoTitle")}>
                    {t("element.drawerInfoText")}
                </SofaBanner>
                <SofaButton variant="subtle" size="sm" onClick={onOpenAdvanced}>
                    {t("channels.openElementAdvanced")}
                </SofaButton>
            </div>
        </SofaDrawer>
    );
}
