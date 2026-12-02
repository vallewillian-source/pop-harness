import { useCallback, useEffect, useMemo, useState } from "react";
import { SofaBanner, SofaSkeleton } from "@sofacoding/sofa-ui";
import { getAgent } from "../../api/agents";
import { ApiError } from "../../api/client";
import {
    agentRouting,
    saveRouting,
    validateRouting,
    type Routing,
} from "../../api/routing";
import type { Departamento } from "../../api/structure";
import { useI18n } from "../../i18n";
import { useGuardChanges } from "../../components/GuardChanges";
import { useAgentWorkspace } from "../../components/agents/agentData";
import { AgentSaveBar } from "../../components/agents/AgentSaveBar";
import { ChannelCard } from "../../components/agents/service/ChannelCard";
import { HandoffCard } from "../../components/agents/service/HandoffCard";
import { DepartmentDialog } from "../../components/agents/service/DepartmentDialog";
import { routingChange } from "../../components/agents/service/routingChange";
import { CHANNEL_IDS, channelState } from "../../components/agents/service/channels";
import "../../styles/agent-service.css";

const API_FIELDS: Record<string, string> = {
    department: "defaultDepartment",
    handoff: "humanHandoff",
    handoff_department: "handoffDepartment",
    jev_json: "reasons",
};

function sameRouting(a: Routing, b: Routing): boolean {
    return (
        a["defaultDepartment"] === b["defaultDepartment"] &&
        a["humanHandoff"] === b["humanHandoff"] &&
        a["handoffDepartment"] === b["handoffDepartment"] &&
        JSON.stringify(a["reasons"].map((reason) => reason.trim()).filter((reason) => reason !== "")) ===
            JSON.stringify(
                b["reasons"].map((reason) => reason.trim()).filter((reason) => reason !== ""),
            )
    );
}

export function AgentServiceTab() {
    const { orgId, agentId, agent, integrations, departments, replaceAgent } = useAgentWorkspace();
    const { translate } = useI18n();
    const guard = useGuardChanges();

    const [draft, setDraft] = useState<Routing | null>(null);
    const [errors, setErrors] = useState<Record<string, string>>({});
    const [conflict, setConflict] = useState<string | null>(null);
    const [failure, setFailure] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const [saving, setSaving] = useState(false);
    const [createdDepartments, setCreatedDepartments] = useState<Departamento[]>([]);
    const [departmentOpen, setDepartmentOpen] = useState(false);

    const saved = useMemo(() => (agent === null ? null : agentRouting(agent)), [agent]);
    const allDepartments = useMemo(
        () => [...departments, ...createdDepartments.filter((item) => !departments.some((known) => known.id === item.id))],
        [departments, createdDepartments],
    );

    useEffect(() => {
        if (saved !== null && draft === null) setDraft(saved);
    }, [saved, draft]);

    const dirty = saved !== null && draft !== null && !sameRouting(saved, draft);
    const base = `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}`;

    const change = useCallback((partial: Partial<Routing>) => {
        setNotice(null);
        setDraft((current) => (current === null ? current : { ...current, ...partial }));
    }, []);

    const discard = useCallback(() => {
        if (saved === null) return;
        setDraft(saved);
        setErrors({});
        setConflict(null);
        setFailure(null);
        setNotice(translate("agentServiceTab.discarded"));
    }, [saved, translate]);

    const save = useCallback(async (): Promise<boolean> => {
        if (agent === null || saved === null || draft === null) return true;
        const found = validateRouting(draft);
        setErrors(found);
        setConflict(null);
        setFailure(null);
        setNotice(null);
        if (Object.keys(found).length > 0) return false;

        const changeSet = routingChange(saved, draft, agent.jev);
        if (Object.keys(changeSet).length === 0) {
            setNotice(translate("agentServiceTab.nothingToSave"));
            return true;
        }

        setSaving(true);
        try {
            const recorded = await saveRouting(orgId, agentId, agent.version, changeSet);
            replaceAgent(recorded);
            setDraft(agentRouting(recorded));
            setNotice(translate("agentServiceTab.savedNotice", { version: recorded.version }));
            return true;
        } catch (error) {
            if (error instanceof ApiError && error.status === 412) {
                const version = await getAgent(orgId, agentId).then(
                    (current) => current.version,
                    () => null,
                );
                setConflict(
                    version === null
                        ? translate("agentServiceTab.conflictBody")
                        : translate("agentServiceTab.conflictBodyVersion", { version }),
                );
                return false;
            }
            if (error instanceof ApiError) {
                const details = error.details as Record<string, unknown> | null | undefined;
                const field = typeof details?.["field"] === "string" ? details["field"] : "";
                const reason = typeof details?.["reason"] === "string" ? details["reason"] : null;
                const key = API_FIELDS[field];
                if (key !== undefined && reason !== null) {
                    setErrors((current) => ({ ...current, [key]: reason }));
                    return false;
                }
                setFailure(
                    reason !== null
                        ? translate("agentServiceTab.errorWithDetails", {
                              message: error.message,
                              reason,
                              code: error.code,
                          })
                        : translate("agentServiceTab.errorWithCode", {
                              message: error.message,
                              code: error.code,
                          }),
                );
                return false;
            }
            setFailure(translate("agentServiceTab.unexpectedSaveError"));
            return false;
        } finally {
            setSaving(false);
        }
    }, [agent, saved, draft, orgId, agentId, replaceAgent, translate]);

    useEffect(() => {
        if (draft === null) return;
        guard.register({ dirty, save });
    }, [guard, dirty, save, draft]);

    useEffect(() => () => guard.register(null), [guard]);

    useEffect(() => {
        function onKeyDown(event: KeyboardEvent) {
            if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
                event.preventDefault();
                if (dirty && !saving) void save();
            }
        }
        window.addEventListener("keydown", onKeyDown);
        return () => window.removeEventListener("keydown", onKeyDown);
    }, [dirty, saving, save]);

    if (draft === null) {
        return (
            <div className="poph-svc" aria-busy="true">
                <SofaSkeleton lines={5} />
            </div>
        );
    }

    const openChannels = () => guard.tryNavigate(`/orgs/${encodeURIComponent(orgId)}/channels`);
    const openElement = () =>
        guard.tryNavigate(`/orgs/${encodeURIComponent(orgId)}/channels/element`);
    const openTest = () => guard.tryNavigate(`${base}/test-chat`);

    return (
        <div className="poph-svc">
            <header className="poph-svc__head">
                <h2 className="poph-svc__title">{translate("agentServiceTab.title")}</h2>
                <p className="poph-svc__subtitle">{translate("agentServiceTab.subtitle")}</p>
            </header>

            <div className="poph-svc__channels">
                {CHANNEL_IDS.map((id) => (
                    <ChannelCard
                        key={id}
                        state={channelState(integrations, id)}
                        onManage={id === "element" ? openElement : openChannels}
                        onTest={openTest}
                    />
                ))}
            </div>

            {(conflict !== null || failure !== null || notice !== null) && (
                <div className="poph-svc__feedback">
                    {conflict !== null && (
                        <SofaBanner tone="warn" title={translate("agentServiceTab.conflictTitle")}>
                            {conflict}
                        </SofaBanner>
                    )}
                    {failure !== null && (
                        <SofaBanner tone="danger" title={translate("agentServiceTab.saveErrorTitle")}>
                            {failure}
                        </SofaBanner>
                    )}
                    {notice !== null && conflict === null && failure === null && (
                        <p className="poph-svc__notice" role="status">
                            {notice}
                        </p>
                    )}
                </div>
            )}

            <HandoffCard
                draft={draft}
                departments={allDepartments}
                errors={errors}
                onChange={change}
                onCreateDepartment={() => setDepartmentOpen(true)}
            />

            <AgentSaveBar
                className="poph-svc__save"
                dirty={dirty}
                saving={saving}
                onSave={() => void save()}
                onDiscard={discard}
            />

            <DepartmentDialog
                open={departmentOpen}
                onOpenChange={setDepartmentOpen}
                onCreated={(department) => {
                    setCreatedDepartments((current) => [...current, department]);
                    setDraft((current) => {
                        if (current === null) return current;
                        if (current["defaultDepartment"] === null) {
                            return { ...current, defaultDepartment: department.id };
                        }
                        if (current["humanHandoff"] && current["handoffDepartment"] === null) {
                            return { ...current, handoffDepartment: department.id };
                        }
                        return current;
                    });
                    setNotice(
                        translate("agentServiceTab.departmentCreated", { name: department.name }),
                    );
                }}
            />
        </div>
    );
}
