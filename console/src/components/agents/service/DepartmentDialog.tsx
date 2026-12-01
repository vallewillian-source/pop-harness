import { useState } from "react";
import { SofaBanner, SofaButton, SofaField, SofaInput, SofaModal } from "@sofacoding/sofa-ui";
import { createStructure, type Departamento } from "../../../api/structure";
import { useI18n } from "../../../i18n";
import { useAgentWorkspace } from "../agentData";

export type DepartmentDialogProps = {
    open: boolean;
    onOpenChange: (open: boolean) => void;
    onCreated: (department: Departamento) => void;
};

export function DepartmentDialog({ open, onOpenChange, onCreated }: DepartmentDialogProps) {
    const { orgId } = useAgentWorkspace();
    const { translate } = useI18n();
    const [name, setName] = useState("");
    const [nameError, setNameError] = useState("");
    const [failure, setFailure] = useState("");
    const [creating, setCreating] = useState(false);

    const reset = () => {
        setName("");
        setNameError("");
        setFailure("");
    };

    const close = () => {
        if (creating) return;
        reset();
        onOpenChange(false);
    };

    const submit = async () => {
        if (creating) return;
        const trimmed = name.trim();
        if (trimmed === "") {
            setNameError(translate("agentServiceTab.departmentNameRequired"));
            return;
        }
        setCreating(true);
        setNameError("");
        setFailure("");
        try {
            const created = await createStructure("departamento", orgId, { name: trimmed });
            onCreated(created as Departamento);
            reset();
            onOpenChange(false);
        } catch (error) {
            setFailure(
                error instanceof Error
                    ? error.message
                    : translate("agentServiceTab.departmentCreateFailed"),
            );
        } finally {
            setCreating(false);
        }
    };

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next) close();
            }}
            title={translate("agentServiceTab.newDepartmentTitle")}
            description={translate("agentServiceTab.newDepartmentDescription")}
            closeLabel={translate("agentServiceTab.closeDepartmentDialog")}
            size="sm"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={creating} onClick={close}>
                        {translate("common.cancel")}
                    </SofaButton>
                    <SofaButton variant="primary" loading={creating} onClick={() => void submit()}>
                        {translate("agentServiceTab.createDepartment")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-svc__dialog">
                {failure !== "" && (
                    <SofaBanner tone="danger" title={translate("agentServiceTab.departmentCreateFailed")}>
                        {failure}
                    </SofaBanner>
                )}
                <form
                    onSubmit={(event) => {
                        event.preventDefault();
                        void submit();
                    }}
                    noValidate
                >
                    <SofaField
                        label={translate("agentServiceTab.departmentName")}
                        error={nameError === "" ? undefined : nameError}
                        required
                        htmlFor="poph-svc-setor-nome"
                    >
                        {(control) => (
                            <SofaInput
                                id={control.id}
                                required={control.required}
                                aria-describedby={control.describedBy}
                                invalid={control.invalid}
                                placeholder={translate("agentServiceTab.departmentNamePlaceholder")}
                                value={name}
                                autoComplete="off"
                                onChange={(event) => setName(event.target.value)}
                            />
                        )}
                    </SofaField>
                </form>
            </div>
        </SofaModal>
    );
}
