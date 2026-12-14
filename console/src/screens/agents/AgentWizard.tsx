import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useNavigate, useParams, useSearchParams } from "react-router-dom";
import {
    IconArrowLeft,
    IconArrowRight,
    IconPlay,
    SofaBanner,
    SofaButton,
    SofaCard,
} from "@sofacoding/sofa-ui";
import { createAgent } from "../../api/agents";
import { useCapabilities } from "../../api/capabilities";
import { companyDescription } from "../../components/company/companyData";
import { getOrg } from "../../api/orgs";
import {
    defaultStructured,
    IDIOMAS,
    saveInstructions,
    type Structured,
} from "../../api/instructions";
import { linkGroup, listGroups, listItems, type KnowledgeGroup } from "../../api/knowledge";
import {
    createStructure,
    listStructure,
    type Department,
} from "../../api/structure";
import { agentsPath, agentBasePath } from "../../components/agents/agentRoutes";
import { useI18n } from "../../i18n";
import { NewDepartmentDialog } from "../../components/agents/wizard/NewDepartmentDialog";
import { StepIdentity } from "../../components/agents/wizard/StepIdentity";
import { StepKnowledge } from "../../components/agents/wizard/StepKnowledge";
import { StepReview, type ReviewGroup } from "../../components/agents/wizard/StepReview";
import { StepSpeech } from "../../components/agents/wizard/StepSpeech";
import { WizardStepper, type StepperEntry } from "../../components/agents/wizard/WizardStepper";
import { WizardSummary } from "../../components/agents/wizard/WizardSummary";
import {
    TEMPLATE_REVIEW_KEYS,
    TONE_REVIEW_KEYS,
    templateAuthoredText,
    templateById,
    templateFromQuery,
} from "../../components/agents/wizard/templates";
import {
    ESSENTIAL_TOOLS,
    emptyDraft,
    type TemplateId,
    type WizardDraft,
    type WizardErrors,
    type WizardStep,
    type WizardTone,
} from "../../components/agents/wizard/wizardTypes";
import "../../styles/agent-wizard.css";

const NAME_MIN = 3;
const NAME_MAX = 120;

function failureText(failure: unknown): string {
    if (failure instanceof Error && failure.message !== "") return failure.message;
    return String(failure);
}

function toneStyle(tone: WizardTone | null): string {
    if (tone === "warm") return "friendly";
    return "professional";
}

function structuredFrom(
    draft: WizardDraft,
    company: string,
    companyDescriptionText: string,
): Structured {
    const base = defaultStructured();
    base.identity = {
        name: draft.name.trim(),
        role: draft.role.trim(),
        company,
        company_description: companyDescriptionText,
    };
    base.scope = {
        ...base.scope,
        does: draft.does.trim(),
        does_not: draft.doesNot.trim(),
    };
    base.tone = {
        ...base.tone,
        language: draft.language,
        style: toneStyle(draft.tone),
    };
    base.tools = base.tools.map((tool) => ({
        ...tool,
        enabled: ESSENTIAL_TOOLS.includes(tool.name),
    }));
    return base;
}

export function AgentWizard() {
    const { orgId = "" } = useParams();
    const navigate = useNavigate();
    const [searchParams] = useSearchParams();
    const { translate: t } = useI18n();

    const [step, setStep] = useState<WizardStep>(1);
    const [draft, setDraft] = useState<WizardDraft>(() => emptyDraft());
    const [errors, setErrors] = useState<WizardErrors>({});
    const [saving, setSaving] = useState(false);
    const [createError, setCreateError] = useState<string | null>(null);
    const [createdId, setCreatedId] = useState<string | null>(null);
    const [departmentDialog, setDepartmentDialog] = useState(false);

    const [orgName, setOrgName] = useState("");
    const [orgDescription, setOrgDescription] = useState("");
    const { capabilities } = useCapabilities(orgId);

    const [departments, setDepartments] = useState<Department[]>([]);
    const [departmentsLoading, setDepartmentsLoading] = useState(true);
    const [departmentsError, setDepartmentsError] = useState(false);
    const [departmentTick, setDepartmentTick] = useState(0);

    const [groups, setGroups] = useState<KnowledgeGroup[]>([]);
    const [groupsLoading, setGroupsLoading] = useState(true);
    const [groupsError, setGroupsError] = useState(false);
    const [groupTick, setGroupTick] = useState(0);

    const [counts, setCounts] = useState<Record<string, number | null>>({});
    const photo = useRef<string | null>(null);

    useEffect(() => {
        let alive = true;
        getOrg(orgId).then(
            (org) => {
                if (alive) {
                    setOrgName(org.name);
                    setOrgDescription(companyDescription(org.config));
                }
            },
            () => undefined,
        );
        return () => {
            alive = false;
        };
    }, [orgId]);

    useEffect(() => {
        let alive = true;
        setDepartmentsLoading(true);
        setDepartmentsError(false);
        listStructure("department", orgId).then(
            (items) => {
                if (!alive) return;
                setDepartments(items as Department[]);
                setDepartmentsLoading(false);
            },
            () => {
                if (!alive) return;
                setDepartmentsError(true);
                setDepartmentsLoading(false);
            },
        );
        return () => {
            alive = false;
        };
    }, [orgId, departmentTick]);

    useEffect(() => {
        let alive = true;
        setGroupsLoading(true);
        setGroupsError(false);
        listGroups(orgId).then(
            (items) => {
                if (!alive) return;
                setGroups(items);
                setGroupsLoading(false);
            },
            () => {
                if (!alive) return;
                setGroupsError(true);
                setGroupsLoading(false);
            },
        );
        return () => {
            alive = false;
        };
    }, [orgId, groupTick]);

    useEffect(() => {
        if (groups.length === 0) {
            setCounts({});
            return;
        }
        let alive = true;
        Promise.all(
            groups.map((group) =>
                listItems(orgId, group.id).then(
                    (items) => [group.id, items.length] as const,
                    () => [group.id, null] as const,
                ),
            ),
        ).then((entries) => {
            if (!alive) return;
            setCounts(Object.fromEntries(entries));
        });
        return () => {
            alive = false;
        };
    }, [orgId, groups]);

    useEffect(
        () => () => {
            if (photo.current !== null) URL.revokeObjectURL(photo.current);
        },
        [],
    );

    const applyTemplate = useCallback((id: TemplateId) => {
        const spec = templateById(id);
        setDraft((previous) => {
            const text = templateAuthoredText(id, previous.language);
            return {
                ...previous,
                template: id,
                tone: spec?.tone ?? null,
                does: text.does,
                doesNot: text.doesNot,
            };
        });
    }, []);

    const queryTemplate = templateFromQuery(searchParams.get("modelo"));
    const queryApplied = useRef(false);
    useEffect(() => {
        if (queryApplied.current || queryTemplate === null) return;
        queryApplied.current = true;
        applyTemplate(queryTemplate);
    }, [applyTemplate, queryTemplate]);

    const patch = useCallback((value: Partial<WizardDraft>) => {
        setDraft((previous) => {
            const next = { ...previous, ...value };
            const language = value.language;
            if (
                language !== undefined &&
                language !== previous.language &&
                previous.template !== null &&
                previous.template !== "blank"
            ) {
                const untouched = templateAuthoredText(previous.template, previous.language);
                const swapped = templateAuthoredText(previous.template, language);
                if (value.does === undefined && previous.does === untouched.does) {
                    next.does = swapped.does;
                }
                if (value.doesNot === undefined && previous.doesNot === untouched.doesNot) {
                    next.doesNot = swapped.doesNot;
                }
            }
            return next;
        });
        setErrors((previous) => {
            const next = { ...previous };
            if (value.name !== undefined && value.name.trim().length >= NAME_MIN) {
                delete next.name;
            }
            if (value.department !== undefined && value.department !== "") {
                delete next.department;
            }
            return next;
        });
    }, []);

    const reloadDepartments = useCallback(() => setDepartmentTick((value) => value + 1), []);
    const reloadGroups = useCallback(() => setGroupTick((value) => value + 1), []);

    const pickPhoto = useCallback((file: File) => {
        if (photo.current !== null) URL.revokeObjectURL(photo.current);
        const url = URL.createObjectURL(file);
        photo.current = url;
        setDraft((previous) => ({ ...previous, photo: url }));
    }, []);

    const removePhoto = useCallback(() => {
        if (photo.current !== null) {
            URL.revokeObjectURL(photo.current);
            photo.current = null;
        }
        setDraft((previous) => ({ ...previous, photo: null }));
    }, []);

    const toggleGroup = useCallback((id: string) => {
        setDraft((previous) => ({
            ...previous,
            groups: previous.groups.includes(id)
                ? previous.groups.filter((item) => item !== id)
                : [...previous.groups, id],
        }));
    }, []);

    function validateIdentity(value: WizardDraft): WizardErrors {
        const found: WizardErrors = {};
        const name = value.name.trim();
        if (name.length < NAME_MIN) found.name = t("agentWizard.nameErrorMin");
        else if (name.length > NAME_MAX) found.name = t("agentWizard.nameErrorMax");
        if (value.department === "") found.department = t("agentWizard.departmentError");
        return found;
    }

    function goNext() {
        if (step === 1) {
            const found = validateIdentity(draft);
            setErrors(found);
            if (Object.keys(found).length > 0) return;
        }
        setCreateError(null);
        setStep((current) => (current < 4 ? ((current + 1) as WizardStep) : current));
    }

    function goBack() {
        setCreateError(null);
        setStep((current) => (current > 1 ? ((current - 1) as WizardStep) : current));
    }

    async function createDepartment(name: string): Promise<string | null> {
        try {
            const created = await createStructure("department", orgId, { name });
            const department = created as Department;
            setDepartments((previous) =>
                [...previous, department].sort((a, b) => a.name.localeCompare(b.name)),
            );
            patch({ department: department.id });
            return null;
        } catch (failure) {
            return failureText(failure);
        }
    }

    async function submit(goTest: boolean) {
        const found = validateIdentity(draft);
        setErrors(found);
        setCreateError(null);
        setCreatedId(null);
        if (Object.keys(found).length > 0) {
            setStep(1);
            return;
        }
        setSaving(true);
        try {
            const agent = await createAgent(orgId, {
                name: draft.name.trim(),
                description: draft.role.trim(),
                department: draft.department,
            });
            let partial = false;
            try {
                await saveInstructions(
                    orgId,
                    agent.id,
                    structuredFrom(draft, orgName, orgDescription),
                    null,
                );
            } catch {
                partial = true;
            }
            for (const groupId of draft.groups) {
                try {
                    await linkGroup(orgId, agent.id, groupId);
                } catch {
                    partial = true;
                }
            }
            if (partial) {
                setCreatedId(agent.id);
                return;
            }
            navigate(
                goTest
                    ? `${agentBasePath(orgId, agent.id)}/test-chat`
                    : `${agentBasePath(orgId, agent.id)}/instructions`,
            );
        } catch (failure) {
            setCreateError(failureText(failure));
        } finally {
            setSaving(false);
        }
    }

    const entries: StepperEntry[] = [
        { step: 1, label: t("agentWizard.stepIdentity") },
        { step: 2, label: t("agentTabs.speech") },
        { step: 3, label: t("agentTabs.knowledge") },
        { step: 4, label: t("agentWizard.stepReview") },
    ];
    const nextEntry = entries.find((entry) => entry.step === step + 1);

    const departmentName =
        departments.find((department) => department.id === draft.department)?.name ?? null;
    const languageOption = IDIOMAS.find((item) => item.value === draft.language);
    const languageLabel = languageOption === undefined ? draft.language : t(languageOption.labelKey);
    const toneLabel = draft.tone === null ? null : t(TONE_REVIEW_KEYS[draft.tone]);
    const templateLabel =
        draft.template === null || draft.template === "blank"
            ? null
            : t(TEMPLATE_REVIEW_KEYS[draft.template]);

    const selectedGroups = useMemo(
        () => groups.filter((group) => draft.groups.includes(group.id)),
        [groups, draft.groups],
    );
    const passages = selectedGroups.reduce((total, group) => {
        const found = counts[group.id];
        return total + (typeof found === "number" ? found : 0);
    }, 0);
    const passagesKnown = selectedGroups.every(
        (group) => typeof counts[group.id] === "number",
    );

    const knowledgeLabel = (() => {
        const amount = selectedGroups.length;
        if (amount === 0) return t("agentWizard.summaryKnowledgeFallback");
        if (!passagesKnown) {
            return amount === 1
                ? t("agentWizard.summaryKnowledgeOne")
                : t("agentWizard.summaryKnowledgeMany", { count: amount });
        }
        return amount === 1
            ? t("agentWizard.summaryKnowledgeTotalOne", { passages })
            : t("agentWizard.summaryKnowledgeTotalMany", { groups: amount, passages });
    })();

    const reviewGroups: ReviewGroup[] = selectedGroups.map((group) => ({
        name: group.name,
        count: counts[group.id] ?? null,
    }));
    const aiConnected = capabilities === null ? null : capabilities.llm.configured;
    const searchReady = capabilities === null ? null : capabilities.search.ready;

    return (
        <div className="poph-wz">
            <header className="poph-wz__header">
                <div className="poph-wz__heading">
                    <h1 className="poph-wz__title">{t("agentWizard.pageTitle")}</h1>
                    <p className="poph-wz__subtitle">{t("agentWizard.pageSubtitle")}</p>
                </div>
                <SofaButton
                    variant="subtle"
                    size="sm"
                    icon={<IconArrowLeft size={14} />}
                    onClick={() => navigate(agentsPath(orgId))}
                >
                    {t("agentWizard.backToAgents")}
                </SofaButton>
            </header>

            <WizardStepper
                entries={entries}
                current={step}
                label={t("agentWizard.stepsLabel")}
                onSelect={setStep}
            />

            <div className="poph-wz__body">
                <div className="poph-wz__main">
                    <SofaCard padding="none" className="poph-wz-card">
                        {step === 1 ? (
                            <StepIdentity
                                draft={draft}
                                errors={errors}
                                departments={departments}
                                departmentsLoading={departmentsLoading}
                                departmentsError={departmentsError}
                                onRetryDepartments={reloadDepartments}
                                onPatch={patch}
                                onPhotoFile={pickPhoto}
                                onRemovePhoto={removePhoto}
                                onNewDepartment={() => setDepartmentDialog(true)}
                            />
                        ) : null}
                        {step === 2 ? (
                            <StepSpeech
                                draft={draft}
                                onPatch={patch}
                                onTemplate={applyTemplate}
                            />
                        ) : null}
                        {step === 3 ? (
                            <StepKnowledge
                                groups={groups}
                                counts={counts}
                                selected={draft.groups}
                                loading={groupsLoading}
                                error={groupsError}
                                onRetry={reloadGroups}
                                onToggle={toggleGroup}
                            />
                        ) : null}
                        {step === 4 ? (
                            <StepReview
                                draft={draft}
                                departmentName={
                                    departmentName ?? t("agentWizard.summaryDepartmentFallback")
                                }
                                languageLabel={languageLabel}
                                templateLabel={templateLabel}
                                toneLabel={toneLabel}
                                groups={reviewGroups}
                                aiConnected={aiConnected}
                                searchReady={searchReady}
                                onToggleOpenTest={(value) => patch({ openTest: value })}
                            />
                        ) : null}
                    </SofaCard>

                    {createdId === null ? null : (
                        <SofaBanner
                            tone="warn"
                            title={t("agentWizard.partialTitle")}
                            action={
                                <SofaButton
                                    variant="subtle"
                                    size="sm"
                                    onClick={() =>
                                        navigate(
                                            `${agentBasePath(orgId, createdId)}/instructions`,
                                        )
                                    }
                                >
                                    {t("agentWizard.partialOpen")}
                                </SofaButton>
                            }
                        >
                            <span className="poph-wz-banner__body">
                                {t("agentWizard.partialBody")}
                            </span>
                        </SofaBanner>
                    )}

                    {createError === null ? null : (
                        <SofaBanner tone="danger" title={t("agentWizard.createErrorTitle")}>
                            <span className="poph-wz-banner__body">
                                {createError}
                                <br />
                                {t("agentWizard.createErrorHint")}
                            </span>
                        </SofaBanner>
                    )}

                    <div className="poph-wz__nav">
                        <div className="poph-wz__nav-left">
                            <SofaButton
                                variant="subtle"
                                size="md"
                                disabled={saving}
                                onClick={() => navigate(agentsPath(orgId))}
                            >
                                {t("common.cancel")}
                            </SofaButton>
                            {step === 1 ? null : (
                                <SofaButton
                                    variant="secondary"
                                    size="md"
                                    disabled={saving}
                                    icon={<IconArrowLeft size={14} />}
                                    onClick={goBack}
                                >
                                    {t("agentWizard.back")}
                                </SofaButton>
                            )}
                        </div>
                        <div className="poph-wz__nav-right">
                            {step === 4 ? (
                                <>
                                    <SofaButton
                                        variant="secondary"
                                        size="md"
                                        disabled={saving || createdId !== null}
                                        onClick={() => void submit(false)}
                                    >
                                        {t("agentWizard.create")}
                                    </SofaButton>
                                    <SofaButton
                                        variant="primary"
                                        size="md"
                                        className="poph-wz__next"
                                        loading={saving}
                                        disabled={saving || createdId !== null}
                                        onClick={() => void submit(draft.openTest)}
                                    >
                                        {draft.openTest
                                            ? t("agentWizard.createAndTest")
                                            : t("agentWizard.createOnly")}
                                        {draft.openTest ? <IconPlay size={14} /> : null}
                                    </SofaButton>
                                </>
                            ) : (
                                <SofaButton
                                    variant="primary"
                                    size="md"
                                    className="poph-wz__next"
                                    disabled={saving || createdId !== null}
                                    onClick={goNext}
                                >
                                    {t("agentWizard.next", {
                                        step: nextEntry?.label ?? "",
                                    })}
                                    <IconArrowRight size={14} />
                                </SofaButton>
                            )}
                        </div>
                    </div>
                </div>

                <WizardSummary
                    name={draft.name.trim() === "" ? t("agentWizard.summaryNameFallback") : draft.name.trim()}
                    role={
                        draft.role.trim() === ""
                            ? t("agentWizard.summaryRoleFallback")
                            : draft.role.trim()
                    }
                    photo={draft.photo}
                    department={departmentName ?? t("agentWizard.summaryDepartmentFallback")}
                    tone={toneLabel ?? t("agentWizard.summaryToneFallback")}
                    language={languageLabel}
                    knowledge={knowledgeLabel}
                />
            </div>

            <NewDepartmentDialog
                open={departmentDialog}
                onOpenChange={setDepartmentDialog}
                onCreate={createDepartment}
            />
        </div>
    );
}
