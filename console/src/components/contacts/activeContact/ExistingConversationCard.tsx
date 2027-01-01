import {
    SofaAvatar,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaStatusIndicator,
    SofaTag,
} from "@sofacoding/sofa-ui";
import type { ActiveContactExisting } from "../../../api/activeContact";
import type { ActiveContactDestinationChoice } from "../../../contacts/activeContactState";
import { useI18n } from "../../../i18n";
import { DepartmentAvatar } from "../../departments/DepartmentAvatar";
import { shortAttendantName } from "./logic";

export type ExistingConversationCardProps = {
    readonly existing: ActiveContactExisting;
    readonly contactName: string;
    readonly contactPhone: string;
    readonly destination: ActiveContactDestinationChoice;
    readonly busy: boolean;
    readonly onReopen: () => void;
    readonly onSeparate: () => void;
};

export function ExistingConversationCard({
    existing,
    contactName,
    contactPhone,
    destination,
    busy,
    onReopen,
    onSeparate,
}: ExistingConversationCardProps) {
    const { translate: t } = useI18n();
    const personalScope = existing.scope === "personal";
    const closed = existing.status === "closed";
    const attendant = existing.attended_by ?? null;
    const attendantName = attendant?.name?.trim() ?? "";
    const attended = !personalScope && !closed && attendant !== null;
    const department =
        existing.department ??
        (destination.kind === "department"
            ? { id: destination.departmentId, name: destination.departmentName }
            : null);
    const departmentName = department?.name ?? "";

    let callout: string | null = null;
    if (attended && attendantName !== "") {
        callout =
            attendant.kind === "agent"
                ? t("activeContact.takeoverHintAssistant", { name: attendantName })
                : t("activeContact.takeoverHint", {
                      name: attendantName,
                      shortName: shortAttendantName(attendantName),
                  });
    }

    let primaryLabel: string;
    if (personalScope) {
        primaryLabel = t("activeContact.open");
    } else if (attended) {
        primaryLabel = t("activeContact.takeover");
    } else if (departmentName !== "") {
        primaryLabel = t("activeContact.reopenAndTakeover", { department: departmentName });
    } else {
        primaryLabel = t("activeContact.open");
    }
    const showSeparate = !personalScope && destination.kind === "personal";

    const name = contactName.trim();
    const phone = contactPhone.trim();
    const displayName = name !== "" ? name : phone !== "" ? phone : "?";
    const showPhone = phone !== "" && phone !== name;

    return (
        <SofaCard variant="glass" padding="none" className="poph-ac__existing">
            <div className="poph-ac__existing-inner">
                <div className="poph-ac__existing-head">
                    <SofaAvatar name={displayName} size={36} className="poph-ac__existing-avatar" />
                    <div className="poph-ac__existing-text">
                        {name !== "" && <p className="poph-ac__existing-name">{name}</p>}
                        {showPhone && <p className="poph-ac__existing-phone">{phone}</p>}
                    </div>
                </div>
                <div className="poph-ac__existing-meta">
                    {personalScope ? (
                        <SofaTag tier="quiet" className="poph-ac__personal-tag">
                            {t("activeContact.personalTag")}
                        </SofaTag>
                    ) : department !== null ? (
                        <span className="poph-ac__existing-department">
                            <DepartmentAvatar id={department.id} name={department.name} size={20} />
                            <span className="poph-ac__existing-department-name">
                                {department.name}
                            </span>
                        </span>
                    ) : null}
                    <SofaStatusIndicator tone={closed ? "muted" : "success"}>
                        {closed ? t("activeContact.statusClosed") : t("activeContact.statusOpen")}
                    </SofaStatusIndicator>
                </div>
                {callout !== null && (
                    <SofaBanner tone="info" className="poph-ac__callout">
                        {callout}
                    </SofaBanner>
                )}
                <div className="poph-ac__existing-actions">
                    <SofaButton
                        variant="primary"
                        fullWidth
                        loading={busy}
                        disabled={busy}
                        onClick={onReopen}
                        className="poph-ac__existing-button"
                    >
                        {primaryLabel}
                    </SofaButton>
                    {showSeparate && (
                        <>
                            <SofaButton
                                variant="secondary"
                                fullWidth
                                disabled={busy}
                                onClick={onSeparate}
                                className="poph-ac__existing-button"
                            >
                                {t("activeContact.separate")}
                            </SofaButton>
                            <p className="poph-ac__hint">{t("activeContact.separateHint")}</p>
                        </>
                    )}
                </div>
            </div>
        </SofaCard>
    );
}
