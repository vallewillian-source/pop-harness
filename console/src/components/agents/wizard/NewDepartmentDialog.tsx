import { useState } from "react";
import { SofaButton, SofaField, SofaInput, SofaModal } from "@sofacoding/sofa-ui";
import { useI18n } from "../../../i18n";

export type NewDepartmentDialogProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onCreate: (name: string) => Promise<string | null>;
};

export function NewDepartmentDialog({ open, onOpenChange, onCreate }: NewDepartmentDialogProps) {
    const { translate: t } = useI18n();
    const [name, setName] = useState("");
    const [error, setError] = useState<string | null>(null);
    const [saving, setSaving] = useState(false);

    function close() {
        setName("");
        setError(null);
        onOpenChange(false);
    }

    async function submit() {
        const value = name.trim();
        if (value.length === 0) {
            setError(t("agentWizard.newDepartmentNameError"));
            return;
        }
        setSaving(true);
        setError(null);
        const failure = await onCreate(value);
        setSaving(false);
        if (failure !== null) {
            setError(failure);
            return;
        }
        setName("");
        onOpenChange(false);
    }

    return (
        <SofaModal
            open={open}
            onOpenChange={(isOpen) => {
                if (!isOpen) close();
            }}
            title={t("agentWizard.newDepartmentTitle")}
            description={t("agentWizard.newDepartmentDescription")}
            closeLabel={t("agentWizard.newDepartmentClose")}
            size="sm"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={saving} onClick={close}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={saving}
                        disabled={saving}
                        onClick={() => void submit()}
                    >
                        {t("agentWizard.newDepartmentSubmit")}
                    </SofaButton>
                </>
            }
        >
            <SofaField label={t("agentWizard.newDepartmentName")} error={error ?? undefined}>
                {({ id, describedBy, invalid, required }) => (
                    <SofaInput
                        id={id}
                        value={name}
                        maxLength={120}
                        autoComplete="off"
                        aria-describedby={describedBy}
                        invalid={invalid}
                        required={required}
                        onChange={(event) => setName(event.target.value)}
                        onKeyDown={(event) => {
                            if (event.key === "Enter") {
                                event.preventDefault();
                                void submit();
                            }
                        }}
                    />
                )}
            </SofaField>
        </SofaModal>
    );
}
