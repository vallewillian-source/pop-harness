import { useCallback, useEffect, useMemo, useState } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaDrawer,
    SofaSegmentedPresets,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { getAgent } from "../../api/agents";
import { useCapabilities } from "../../api/capabilities";
import {
    agentJev,
    agentModel,
    jevChange,
    modelChanges,
    PRESERVED_KEYS,
    saveModelJev,
    validateModel,
    type JevValues,
    type ModelField,
    type TextModel,
} from "../../api/modelJev";
import { useAgentWorkspace } from "../../components/agents/agentData";
import { AgentSaveBar } from "../../components/agents/AgentSaveBar";
import { useGuardChanges } from "../../components/GuardChanges";
import { ModelCard, type ModelOption } from "../../components/agents/advanced/ModelCard";
import { ServiceCard } from "../../components/agents/advanced/ServiceCard";
import { JevCard } from "../../components/agents/advanced/JevCard";
import {
    activePreset,
    applyModelPreset,
    factoryGates,
    type PresetId,
} from "../../components/agents/advanced/presets";
import { useI18n } from "../../i18n";
import "../../styles/agent-advanced.css";

function sameModel(a: TextModel, b: TextModel): boolean {
    return (Object.keys(a) as ModelField[]).every((field) => a[field].trim() === b[field].trim());
}

function sameJev(a: JevValues, b: JevValues): boolean {
    return (
        a.jevOff === b.jevOff &&
        Object.keys(a.gates).every(
            (gate) => a.gates[gate as keyof JevValues["gates"]] === b.gates[gate as keyof JevValues["gates"]],
        )
    );
}

export function AgentAdvancedTab() {
    const { translate } = useI18n();
    const { orgId, agentId, agent, agents, replaceAgent } = useAgentWorkspace();
    const guard = useGuardChanges();

    const [baseModel, setBaseModel] = useState<TextModel | null>(() =>
        agent === null ? null : agentModel(agent),
    );
    const [draftModel, setDraftModel] = useState<TextModel | null>(() =>
        agent === null ? null : agentModel(agent),
    );
    const [baseJev, setBaseJev] = useState<JevValues | null>(() =>
        agent === null ? null : agentJev(agent.jev),
    );
    const [draftJev, setDraftJev] = useState<JevValues | null>(() =>
        agent === null ? null : agentJev(agent.jev),
    );
    const [version, setVersion] = useState<number>(agent?.version ?? 0);

    const [errors, setErrors] = useState<Partial<Record<ModelField, string>>>({});
    const [saving, setSaving] = useState(false);
    const [conflict, setConflict] = useState<string | null>(null);
    const [saveError, setSaveError] = useState<string | null>(null);
    const [notice, setNotice] = useState<string | null>(null);
    const [jsonOpen, setJsonOpen] = useState(false);

    useEffect(() => {
        if (agent === null) return;
        const model = agentModel(agent);
        const jev = agentJev(agent.jev);
        setBaseModel(model);
        setDraftModel(model);
        setBaseJev(jev);
        setDraftJev(jev);
        setVersion(agent.version);
        setErrors({});
        setConflict(null);
    }, [agent]);

    const dirty =
        baseModel !== null &&
        draftModel !== null &&
        baseJev !== null &&
        draftJev !== null &&
        (!sameModel(baseModel, draftModel) || !sameJev(baseJev, draftJev));

    const preset: PresetId = useMemo(
        () => (draftModel === null ? "custom" : activePreset(draftModel)),
        [draftModel],
    );

    const modelOptions = useMemo(() => {
        const map = new Map<string, ModelOption>();
        for (const item of agents) {
            const provider = (item.provider ?? "").trim();
            const model = (item.model ?? "").trim();
            if (model === "") continue;
            const key = `${provider}\u0000${model}`;
            if (!map.has(key)) map.set(key, { key, provider, model });
        }
        return [...map.values()];
    }, [agents]);

    const { capabilities } = useCapabilities(orgId);
    const instanceDefaultModel = (capabilities?.llm.default_model ?? "").trim();

    const defaultModel = useMemo(() => {
        if (instanceDefaultModel !== "") return instanceDefaultModel;
        const own = (agent?.model ?? "").trim();
        return (
            modelOptions.find((option) => option.model !== own)?.model ??
            modelOptions[0]?.model ??
            null
        );
    }, [agent?.model, modelOptions, instanceDefaultModel]);

    const defaultProvider = useMemo(() => {
        const own = (agent?.model ?? "").trim();
        const option =
            modelOptions.find((item) => item.model !== own) ?? modelOptions[0] ?? null;
        return option === null || option.provider.trim() === "" ? null : option.provider;
    }, [agent?.model, modelOptions]);

    const preservedKeys = useMemo(() => {
        const defined = agent?.jev ?? {};
        const present = PRESERVED_KEYS.map((item) => item.key).filter((key) => key in defined);
        return present.length > 0
            ? present
            : PRESERVED_KEYS.slice(0, 3).map((item) => item.key);
    }, [agent?.jev]);

    const jevPreview = useMemo(() => {
        const current = agent?.jev ?? {};
        if (baseJev === null || draftJev === null) return JSON.stringify(current, null, 2);
        const change = jevChange(agent?.jev, baseJev, draftJev);
        if (change === undefined) return JSON.stringify(current, null, 2);
        try {
            return JSON.stringify(JSON.parse(change), null, 2);
        } catch {
            return change;
        }
    }, [agent?.jev, baseJev, draftJev]);

    const save = useCallback(async (): Promise<boolean> => {
        if (agent === null || baseModel === null || draftModel === null) return true;
        if (baseJev === null || draftJev === null) return true;

        const found = validateModel(draftModel, baseModel);
        if (draftModel.provider.trim() === "" && draftModel.model.trim() === "") {
            delete found.provider;
            delete found.model;
        }
        setErrors(found);
        setConflict(null);
        setSaveError(null);
        setNotice(null);
        if (Object.keys(found).length > 0) return false;

        const modelChange = modelChanges(baseModel, draftModel);
        const jevJson = jevChange(agent.jev, baseJev, draftJev);
        const change = jevJson === undefined ? modelChange : { ...modelChange, jev_json: jevJson };
        if (Object.keys(change).length === 0) {
            setNotice(translate("agentAdvancedTab.nothingToSave"));
            return true;
        }

        setSaving(true);
        try {
            const recorded = await saveModelJev(orgId, agentId, version, change);
            replaceAgent(recorded);
            return true;
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                const current = await getAgent(orgId, agentId).catch(() => null);
                if (current !== null) setVersion(current.version);
                setConflict(
                    translate("agentAdvancedTab.conflictMessage", {
                        versionSuffix:
                            current === null
                                ? ""
                                : translate("agentAdvancedTab.conflictVersionSuffix", {
                                      version: current.version,
                                  }),
                    }),
                );
                return false;
            }
            if (failure instanceof ApiError) {
                const details = failure.details as Record<string, unknown> | null | undefined;
                const field = typeof details?.["field"] === "string" ? details["field"] : "";
                const reason = typeof details?.["reason"] === "string" ? details["reason"] : null;
                const fields = Object.keys(baseModel) as string[];
                if (reason !== null && fields.includes(field)) {
                    setErrors((current) => ({ ...current, [field]: reason }));
                    return false;
                }
                setSaveError(reason ?? failure.message);
                return false;
            }
            setSaveError(translate("agentAdvancedTab.saveErrorUnexpected"));
            return false;
        } finally {
            setSaving(false);
        }
    }, [
        agent,
        agentId,
        baseJev,
        baseModel,
        draftJev,
        draftModel,
        orgId,
        replaceAgent,
        translate,
        version,
    ]);

    useEffect(() => {
        guard.register({ dirty, save });
    }, [guard, dirty, save]);

    useEffect(() => () => guard.register(null), [guard]);

    useEffect(() => {
        const onKey = (event: KeyboardEvent) => {
            if (!(event.ctrlKey || event.metaKey) || event.key.toLowerCase() !== "s") return;
            event.preventDefault();
            if (dirty && !saving) void save();
        };
        window.addEventListener("keydown", onKey);
        return () => window.removeEventListener("keydown", onKey);
    }, [dirty, saving, save]);

    function changeModel(field: ModelField, value: string) {
        setDraftModel((current) => (current === null ? current : { ...current, [field]: value }));
        setErrors((current) => ({ ...current, [field]: undefined }));
        setNotice(null);
    }

    function changeJev(next: JevValues) {
        setDraftJev(next);
        setNotice(null);
    }

    function changePreset(next: PresetId) {
        if (next === "custom" || draftModel === null) return;
        setDraftModel(applyModelPreset(next, draftModel));
        setErrors({});
        setConflict(null);
        setSaveError(null);
        setNotice(null);
    }

    function restoreDefaults() {
        if (draftModel === null || draftJev === null) return;
        setDraftModel({ ...applyModelPreset("balanced", draftModel), provider: "", model: "" });
        setDraftJev({ jevOff: false, gates: factoryGates() });
        setErrors({});
        setConflict(null);
        setSaveError(null);
        setNotice(translate("agentAdvancedTab.restoredDefaults"));
    }

    function discard() {
        if (baseModel !== null) setDraftModel(baseModel);
        if (baseJev !== null) setDraftJev(baseJev);
        setErrors({});
        setConflict(null);
        setSaveError(null);
        setNotice(null);
    }

    if (agent === null || draftModel === null || draftJev === null) return null;

    const presetItems = [
        { id: "balanced" as const, label: translate("agentAdvancedTab.presetBalanced") },
        { id: "conservative" as const, label: translate("agentAdvancedTab.presetConservative") },
        { id: "custom" as const, label: translate("agentAdvancedTab.presetCustom") },
    ];

    return (
        <div className="poph-av">
            {conflict !== null && (
                <SofaBanner
                    tone="warn"
                    title={translate("agentAdvancedTab.conflictTitle")}
                    className="poph-av__notice"
                >
                    <span className="poph-av__banner-body">{conflict}</span>
                </SofaBanner>
            )}
            {saveError !== null && (
                <SofaBanner
                    tone="danger"
                    title={translate("agentAdvancedTab.saveErrorTitle")}
                    className="poph-av__notice"
                >
                    <span className="poph-av__banner-body">{saveError}</span>
                </SofaBanner>
            )}

            <SofaBanner
                tone="warn"
                className="poph-av__banner"
                title={translate("agentAdvancedTab.bannerTitle")}
                action={
                    <SofaButton
                        variant="secondary"
                        size="sm"
                        disabled={saving}
                        onClick={restoreDefaults}
                    >
                        {translate("agentAdvancedTab.restoreDefaults")}
                    </SofaButton>
                }
            >
                <span className="poph-av__banner-body">
                    {translate("agentAdvancedTab.bannerBody")}
                </span>
            </SofaBanner>

            <SofaSegmentedPresets
                items={presetItems}
                value={preset}
                onChange={changePreset}
                label={translate("agentAdvancedTab.presetsLabel")}
                className="poph-av__presets"
            />

            {notice !== null && (
                <p className="poph-av__status" role="status">
                    {notice}
                </p>
            )}

            <div className="poph-av__columns">
                <div className="poph-av__col">
                    <ModelCard
                        value={draftModel}
                        options={modelOptions}
                        defaultModel={defaultModel}
                        defaultProvider={defaultProvider}
                        errors={errors}
                        disabled={saving}
                        onChange={changeModel}
                    />
                    <ServiceCard
                        value={draftModel}
                        errors={errors}
                        disabled={saving}
                        onChange={changeModel}
                    />
                </div>
                <JevCard
                    value={draftJev}
                    preservedKeys={preservedKeys}
                    disabled={saving}
                    onChange={changeJev}
                    onOpenJson={() => setJsonOpen(true)}
                />
            </div>

            <AgentSaveBar
                dirty={dirty}
                saving={saving}
                onSave={() => void save()}
                onDiscard={discard}
                savedText={
                    !dirty && agent !== null
                        ? translate("agentHeader.saveVersion", { version: agent.version })
                        : undefined
                }
                className="poph-av__save"
            />

            <SofaDrawer
                open={jsonOpen}
                onOpenChange={setJsonOpen}
                title={translate("agentAdvancedTab.jsonTitle")}
                description={translate("agentAdvancedTab.jsonDescription")}
                closeLabel={translate("agentAdvancedTab.jsonClose")}
                size="lg"
                footer={
                    <SofaButton variant="secondary" onClick={() => setJsonOpen(false)}>
                        {translate("agentAdvancedTab.jsonClose")}
                    </SofaButton>
                }
            >
                <pre className="poph-av__json">{jevPreview}</pre>
            </SofaDrawer>
        </div>
    );
}
