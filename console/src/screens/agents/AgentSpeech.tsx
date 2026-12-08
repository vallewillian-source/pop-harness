import { useCallback, useEffect, useState } from "react";
import { SofaBanner, SofaButton, SofaConfirmDialog, SofaSegmentedPresets } from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    EMOJIS,
    ESTILOS,
    FORMATS,
    IDIOMAS,
    TOOLS,
    readInstructions,
    sameInstructions,
    saveInstructions,
    saveInstructionsMarkdown,
    type Instructions,
    type Structured,
} from "../../api/instructions";
import { useAffordance } from "../../assistant";
import { useAgentWorkspace } from "../../components/agents/agentData";
import { AgentSaveBar } from "../../components/agents/AgentSaveBar";
import { useGuardChanges } from "../../components/GuardChanges";
import { useConsoleMode } from "../../components/shell/mode";
import { GuidedInstructions, type GuidedErrors } from "../../components/agents/speech/GuidedInstructions";
import { FreeInstructions } from "../../components/agents/speech/FreeInstructions";
import { FreeModeBanner } from "../../components/agents/speech/FreeModeBanner";
import { InstructionsPreview } from "../../components/agents/speech/InstructionsPreview";
import {
    baseStructured,
    composeMarkdown,
    initialMode,
    isFreeSource,
    structuredFromMarkdown,
    type SpeechMode,
} from "../../components/agents/speech/instructionsDraft";
import { useI18n } from "../../i18n";
import "../../styles/agent-speech.css";

export function AgentSpeech() {
    const { translate } = useI18n();
    const { orgId, agentId, org, agent, instructions, replaceInstructions } = useAgentWorkspace();
    const guard = useGuardChanges();
    const { advanced, setMode: setConsoleMode } = useConsoleMode();

    // Free text is an advanced tool: outside Advanced mode only the guided
    // editor exists. The chosen mode is kept, so turning Advanced back on
    // returns to it (with any free-text draft) untouched.
    const [chosenMode, setMode] = useState<SpeechMode>(() => initialMode(instructions));
    const mode: SpeechMode = advanced ? chosenMode : "guided";
    const [saved, setSaved] = useState<Structured>(() =>
        baseStructured(instructions, agent, org),
    );
    const [draft, setDraft] = useState<Structured>(() =>
        baseStructured(instructions, agent, org),
    );
    const [savedMarkdown, setSavedMarkdown] = useState(instructions?.markdown ?? "");
    const [draftMarkdown, setDraftMarkdown] = useState(instructions?.markdown ?? "");
    const [version, setVersion] = useState<number | null>(instructions?.version ?? null);

    const [saving, setSaving] = useState(false);
    const [refreshing, setRefreshing] = useState(false);
    const [errors, setErrors] = useState<GuidedErrors>({});
    const [conflict, setConflict] = useState<string | null>(null);
    const [saveError, setSaveError] = useState<string | null>(null);
    const [previewError, setPreviewError] = useState<string | null>(null);
    const [info, setInfo] = useState<string | null>(null);
    const [pendingMode, setPendingMode] = useState<SpeechMode | null>(null);
    const [confirmConvert, setConfirmConvert] = useState(false);

    const dirty = mode === "guided" ? !sameInstructions(draft, saved) : draftMarkdown !== savedMarkdown;

    const applyInstructions = useCallback(
        (response: Instructions) => {
            setSaved(response.structured);
            setDraft(response.structured);
            setSavedMarkdown(response.markdown);
            setDraftMarkdown(response.markdown);
            setVersion(response.version);
            setPreviewError(null);
            replaceInstructions(response);
        },
        [replaceInstructions],
    );

    const save = useCallback(async (): Promise<boolean> => {
        setSaveError(null);
        setConflict(null);
        setInfo(null);
        if (!dirty) return true;

        if (mode === "guided") {
            const nameError =
                draft.identity.name.trim() === ""
                    ? translate("instructions.validationNameRequired")
                    : undefined;
            const principlesError = draft.principles.some(
                (principle) => principle.rule.trim() === "",
            )
                ? translate("instructions.validationPrinciplesRequired")
                : undefined;
            setErrors({ name: nameError, principles: principlesError });
            if (nameError !== undefined || principlesError !== undefined) return false;
        } else if (draftMarkdown.trim() === "") {
            setSaveError(translate("agentSpeech.saveErrorEmpty"));
            return false;
        }

        setSaving(true);
        try {
            const response =
                mode === "guided"
                    ? await saveInstructions(orgId, agentId, draft, version)
                    : await saveInstructionsMarkdown(orgId, agentId, draftMarkdown, version);
            applyInstructions(response);
            setErrors({});
            return true;
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                const current = await readInstructions(orgId, agentId).catch(() => null);
                if (current !== null) {
                    setSavedMarkdown(current.markdown);
                    setVersion(current.version);
                }
                setConflict(
                    current !== null
                        ? translate("agentSpeech.conflictMessageVersion", {
                              version: current.version,
                          })
                        : translate("agentSpeech.conflictMessage"),
                );
                return false;
            }
            setSaveError(
                failure instanceof Error
                    ? failure.message
                    : translate("agentSpeech.saveErrorUnexpected"),
            );
            return false;
        } finally {
            setSaving(false);
        }
    }, [
        agentId,
        applyInstructions,
        dirty,
        draft,
        draftMarkdown,
        mode,
        orgId,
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

    const switchMode = useCallback(
        (next: SpeechMode) => {
            if (next === "free" && draftMarkdown.trim() === "") {
                setDraftMarkdown(composeMarkdown(draft, agent?.name ?? "", org?.name ?? ""));
            }
            setMode(next);
            setPendingMode(null);
            setErrors({});
            setSaveError(null);
            setConflict(null);
            setInfo(null);
        },
        [agent?.name, draft, draftMarkdown, org?.name],
    );

    const requestMode = (next: SpeechMode) => {
        if (next === mode || saving) return;
        if (dirty) setPendingMode(next);
        else switchMode(next);
    };

    const discard = () => {
        if (mode === "guided") {
            setDraft(saved);
            setErrors({});
        } else {
            setDraftMarkdown(savedMarkdown);
        }
        setSaveError(null);
        setConflict(null);
        setInfo(null);
    };

    async function refreshPreview() {
        setRefreshing(true);
        setPreviewError(null);
        try {
            const current = await readInstructions(orgId, agentId);
            if (current === null) {
                setSavedMarkdown("");
                return;
            }
            setSavedMarkdown(current.markdown);
            if (!dirty) {
                setSaved(current.structured);
                setDraft(current.structured);
                setVersion(current.version);
            }
        } catch (failure) {
            setPreviewError(failure instanceof Error ? failure.message : "");
        } finally {
            setRefreshing(false);
        }
    }

    function convertToGuided() {
        const parsed = structuredFromMarkdown(savedMarkdown, draft);
        setDraft(parsed.value);
        setMode("guided");
        setConfirmConvert(false);
        setErrors({});
        setSaveError(null);
        setConflict(null);
        setInfo(parsed.found ? null : translate("agentSpeech.convertEmpty"));
    }

    useAffordance({
        id: "agents.mode_guided",
        kind: "tab",
        label: translate("agentSpeech.modeGuided"),
        active: mode === "guided",
        visible: advanced,
        onClick: () => requestMode("guided"),
    });

    useAffordance({
        id: "agents.mode_free",
        kind: "tab",
        label: translate("agentSpeech.modeFree"),
        active: mode === "free",
        visible: advanced,
        onClick: () => requestMode("free"),
    });

    useAffordance({
        id: "agents.name",
        kind: "text",
        label: translate("agentSpeech.nameLabel"),
        value: draft.identity.name,
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                identity: { ...current.identity, name: String(value) },
            })),
    });

    useAffordance({
        id: "agents.role",
        kind: "text",
        label: translate("agentSpeech.roleLabel"),
        value: draft.identity.role,
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                identity: { ...current.identity, role: String(value) },
            })),
    });

    useAffordance({
        id: "agents.language",
        kind: "select",
        label: translate("agentSpeech.languageLabel"),
        value: draft.tone.language,
        options: IDIOMAS.map((item) => item.value),
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                tone: { ...current.tone, language: String(value) },
            })),
    });

    useAffordance({
        id: "agents.tone",
        kind: "select",
        label: translate("agentSpeech.styleLabel"),
        value: draft.tone.style,
        options: ESTILOS.map((item) => item.value),
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                tone: { ...current.tone, style: String(value) },
            })),
    });

    useAffordance({
        id: "agents.emoji",
        kind: "select",
        label: translate("agentSpeech.emojiLabel"),
        value: draft.tone.emoji_policy,
        options: EMOJIS.map((item) => item.value),
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                tone: { ...current.tone, emoji_policy: String(value) },
            })),
    });

    useAffordance({
        id: "agents.format",
        kind: "select",
        label: translate("agentSpeech.formatLabel"),
        value: draft.tone.format,
        options: FORMATS.map((item) => item.value),
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                tone: { ...current.tone, format: String(value) },
            })),
    });

    useAffordance({
        id: "agents.greeting",
        kind: "text",
        label: translate("agentSpeech.doesLabel"),
        value: draft.scope.does,
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                scope: { ...current.scope, does: String(value) },
            })),
    });

    useAffordance({
        id: "agents.does_not",
        kind: "text",
        label: translate("agentSpeech.doesNotLabel"),
        value: draft.scope.does_not,
        visible: mode === "guided",
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                scope: { ...current.scope, does_not: String(value) },
            })),
    });

    useAffordance({
        id: "agents.rules",
        kind: "list",
        label: translate("agentSpeech.rulesTitle"),
        total: draft.principles.length,
        items: draft.principles.map((principle) => principle.rule),
        visible: mode === "guided",
        enabled: !saving,
    });

    useAffordance({
        id: "agents.tools",
        kind: "list",
        label: translate("agentSpeech.toolsTitle"),
        total: TOOLS.length,
        items: draft.tools.filter((tool) => tool.enabled).map((tool) => tool.name),
        visible: mode === "guided",
        enabled: !saving,
    });

    useAffordance({
        id: "agents.extra",
        kind: "text",
        label: translate("agentSpeech.extraLabel"),
        value: draft.extra_instructions,
        visible: mode === "guided" && advanced,
        enabled: !saving,
        onChange: (value) =>
            setDraft((current) => ({
                ...current,
                extra_instructions: String(value),
            })),
    });

    useAffordance({
        id: "agents.markdown",
        kind: "text",
        label: translate("agentSpeech.modeFree"),
        value: draftMarkdown,
        visible: mode === "free",
        enabled: !saving,
        onChange: (value) => setDraftMarkdown(String(value)),
    });

    useAffordance({
        id: "agents.preview",
        kind: "button",
        label: translate("agentSpeech.refreshPreview"),
        enabled: !refreshing,
        onClick: () => void refreshPreview(),
    });

    useAffordance({
        id: "agents.discard",
        kind: "button",
        label: translate("agentHeader.saveDiscard"),
        enabled: dirty && !saving,
        onClick: discard,
    });

    useAffordance({
        id: "agents.save",
        kind: "commit",
        label: translate("agentHeader.saveSubmit"),
        dirty,
        enabled: dirty && !saving,
        visible: mode === "guided",
        summary: translate("agentHeader.saveSubmit"),
        commit: { risk: "R1", destructive: false },
    });

    if (agent === null) return null;

    const modeItems = [
        { id: "guided" as const, label: translate("agentSpeech.modeGuided") },
        { id: "free" as const, label: translate("agentSpeech.modeFree") },
    ];

    return (
        <div className="poph-sp">
            {conflict !== null && (
                <SofaBanner
                    tone="warn"
                    title={translate("agentSpeech.conflictTitle")}
                    className="poph-sp__notice"
                >
                    <span className="poph-sp__banner-body">{conflict}</span>
                </SofaBanner>
            )}
            {saveError !== null && (
                <SofaBanner
                    tone="danger"
                    title={translate("agentSpeech.saveErrorTitle")}
                    className="poph-sp__notice"
                >
                    <span className="poph-sp__banner-body">{saveError}</span>
                </SofaBanner>
            )}
            {info !== null && (
                <SofaBanner tone="info" className="poph-sp__notice">
                    <span className="poph-sp__banner-body">{info}</span>
                </SofaBanner>
            )}

            {advanced ? (
                <div className="poph-sp__mode">
                    <SofaSegmentedPresets
                        items={modeItems}
                        value={mode}
                        onChange={requestMode}
                        label={translate("agentSpeech.modeLabel")}
                        className="poph-sp__mode-switch"
                    />
                    <span className="poph-sp__mode-note">
                        {translate("agentSpeech.sourceOfTruth")}
                    </span>
                </div>
            ) : (
                isFreeSource(instructions) && (
                    <SofaBanner
                        tone="warn"
                        title={translate("agentSpeech.freeHiddenTitle")}
                        className="poph-sp__notice"
                        action={
                            <SofaButton
                                variant="secondary"
                                size="sm"
                                onClick={() => setConsoleMode("advanced")}
                            >
                                {translate("agentSpeech.freeHiddenAction")}
                            </SofaButton>
                        }
                    >
                        <span className="poph-sp__banner-body">
                            {translate("agentSpeech.freeHiddenBody")}
                        </span>
                    </SofaBanner>
                )
            )}

            {mode === "guided" ? (
                <div className="poph-sp__grid">
                    <div className="poph-sp__form">
                        <GuidedInstructions
                            value={draft}
                            errors={errors}
                            disabled={saving}
                            advanced={advanced}
                            onChange={setDraft}
                        />
                    </div>
                    <InstructionsPreview
                        markdown={savedMarkdown}
                        refreshing={refreshing}
                        error={previewError}
                        onRefresh={() => void refreshPreview()}
                    />
                </div>
            ) : (
                <>
                    <FreeModeBanner
                        savedAsFreeText={isFreeSource(instructions)}
                        disabled={saving}
                        onConvert={() => setConfirmConvert(true)}
                    />
                    <div className="poph-sp__grid poph-sp__grid--free">
                        <FreeInstructions
                            markdown={draftMarkdown}
                            disabled={saving}
                            onChange={setDraftMarkdown}
                        />
                        <InstructionsPreview
                            markdown={savedMarkdown}
                            refreshing={refreshing}
                            error={previewError}
                            onRefresh={() => void refreshPreview()}
                        />
                    </div>
                </>
            )}

            <AgentSaveBar
                dirty={dirty}
                saving={saving}
                onSave={() => void save()}
                onDiscard={discard}
                savedText={
                    !dirty && version !== null
                        ? translate("agentHeader.saveVersion", { version })
                        : undefined
                }
                className="poph-sp__save"
            />

            <SofaConfirmDialog
                open={pendingMode !== null}
                onOpenChange={(open) => {
                    if (!open) setPendingMode(null);
                }}
                title={translate("agentSpeech.switchTitle")}
                description={translate("agentSpeech.switchBody")}
                confirmLabel={translate("agentSpeech.switchConfirm")}
                cancelLabel={translate("common.cancel")}
                closeLabel={translate("agentSpeech.dialogClose")}
                tone="danger"
                onConfirm={() => {
                    if (pendingMode !== null) switchMode(pendingMode);
                }}
            />

            <SofaConfirmDialog
                open={confirmConvert}
                onOpenChange={setConfirmConvert}
                title={translate("agentSpeech.convertTitle")}
                description={translate("agentSpeech.convertBody")}
                confirmLabel={translate("agentSpeech.convertConfirm")}
                cancelLabel={translate("common.cancel")}
                closeLabel={translate("agentSpeech.dialogClose")}
                onConfirm={convertToGuided}
            />
        </div>
    );
}
