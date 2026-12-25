import { useCallback, useEffect, useRef, useState } from "react";
import {
    IconEye,
    IconEyeOff,
    IconKey,
    SofaBanner,
    SofaButton,
    SofaCard,
    SofaField,
    SofaIconButton,
    SofaInput,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    getInstanceModel,
    modelConfigured,
    saveInstanceModel,
    testInstanceModel,
    type InstanceModel,
} from "../../api/instanceModel";
import "../../styles/setup.css";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";

type FieldName = "url_base" | "model" | "api_key";

type TestPhase =
    | { kind: "idle" }
    | { kind: "testing" }
    | { kind: "result"; state: string }
    | { kind: "failed"; key: TranslationKey };

type ApplyPhase = "idle" | "saving" | "applying" | "applied" | "reverted" | "timeout" | "failed";

type TestPresentation = { key: TranslationKey; tone: "success" | "warn" | "danger" };

type CandidateBody = { url_base: string; model: string; api_key?: string };

const TEST_RESULTS: Record<string, TestPresentation> = {
    ok_with_tool: { key: "setup.testOkTool", tone: "success" },
    ok_without_tool: { key: "setup.testOkNoTool", tone: "warn" },
    no_connection: { key: "setup.testNoConnection", tone: "danger" },
    key_refused: { key: "setup.testKeyRefused", tone: "danger" },
    model_not_found: { key: "setup.testModelNotFound", tone: "danger" },
    invalid_configuration: { key: "setup.testInvalidConfiguration", tone: "danger" },
    provider_error: { key: "setup.testProviderError", tone: "danger" },
    invalid_response: { key: "setup.testInvalidResponse", tone: "danger" },
};

const FIELD_NAMES: FieldName[] = ["url_base", "model", "api_key"];

function fieldProps(control: SofaFieldControlProps) {
    return {
        id: control.id,
        "aria-describedby": control.describedBy,
        invalid: control.invalid,
        required: control.required,
    };
}

function asFieldName(value: unknown): FieldName | null {
    return FIELD_NAMES.find((candidate) => candidate === value) ?? null;
}

export type ConnectModelCardProps = {
    model: InstanceModel;
    onApplied: (model: InstanceModel) => void;
    pollIntervalMs?: number;
    pollTimeoutMs?: number;
};

export function ConnectModelCard({
    model,
    onApplied,
    pollIntervalMs = 800,
    pollTimeoutMs = 30_000,
}: ConnectModelCardProps) {
    const { translate: t } = useI18n();
    const [address, setAddress] = useState(model.effective.url_base);
    const [modelName, setModelName] = useState(model.effective.model);
    const [apiKey, setApiKey] = useState("");
    const [showKey, setShowKey] = useState(false);
    const [fieldErrors, setFieldErrors] = useState<Partial<Record<FieldName, string>>>({});
    const [serverReadOnly, setServerReadOnly] = useState<Partial<Record<FieldName, string>>>({});
    const [testPhase, setTestPhase] = useState<TestPhase>({ kind: "idle" });
    const [applyPhase, setApplyPhase] = useState<ApplyPhase>("idle");
    const [applyError, setApplyError] = useState<TranslationKey | null>(null);
    const [revertReason, setRevertReason] = useState<string | null>(null);
    const [appliedHasKey, setAppliedHasKey] = useState(false);

    const timerRef = useRef<number | null>(null);
    const aliveRef = useRef(true);
    const generationRef = useRef(0);

    useEffect(() => {
        aliveRef.current = true;
        return () => {
            aliveRef.current = false;
            if (timerRef.current !== null) window.clearTimeout(timerRef.current);
        };
    }, []);

    const sourceLabel = useCallback(
        (source: string): string => {
            if (source === "file") return t("setup.sourceFile");
            if (source === "environment") return t("setup.sourceEnvironment");
            if (source === "saved") return t("setup.sourceSaved");
            return t("setup.sourceDefault");
        },
        [t],
    );

    const readOnlySource = useCallback(
        (field: FieldName): string | null => {
            const fromServer = serverReadOnly[field];
            if (fromServer !== undefined) return fromServer;
            if (field === "url_base" && model.effective.url_base_read_only) {
                return model.effective.url_base_source;
            }
            if (field === "model" && model.effective.model_read_only) {
                return model.effective.model_source;
            }
            if (field === "api_key" && model.effective.key_read_only) {
                return model.effective.key_source;
            }
            return null;
        },
        [model, serverReadOnly],
    );

    const fieldLabel = useCallback(
        (field: FieldName): string =>
            field === "url_base"
                ? t("setup.addressLabel")
                : field === "model"
                  ? t("setup.modelLabel")
                  : t("setup.keyLabel"),
        [t],
    );

    const focusField = useCallback((field: FieldName | null) => {
        const id =
            field === "url_base"
                ? "poph-setup-address"
                : field === "model"
                  ? "poph-setup-model"
                  : field === "api_key"
                    ? "poph-setup-key"
                    : null;
        if (id === null) return;
        window.requestAnimationFrame(() => document.getElementById(id)?.focus());
    }, []);

    const startPolling = useCallback(
        (generation: number) => {
            if (timerRef.current !== null) window.clearTimeout(timerRef.current);
            const startedAt = Date.now();
            const tick = async () => {
                if (!aliveRef.current) return;
                try {
                    const next = await getInstanceModel();
                    if (!aliveRef.current) return;
                    if (next.reload.generation >= generation) {
                        if (next.reload.state === "applied") {
                            setApplyPhase("applied");
                            setRevertReason(null);
                            setAppliedHasKey(modelConfigured(next));
                            onApplied(next);
                            return;
                        }
                        if (next.reload.state === "reverted") {
                            setApplyPhase("reverted");
                            setRevertReason(
                                (next.reload.reason ?? "").trim() !== ""
                                    ? (next.reload.reason ?? "").trim()
                                    : null,
                            );
                            return;
                        }
                    }
                } catch {
                    void 0;
                }
                if (!aliveRef.current) return;
                if (Date.now() - startedAt >= pollTimeoutMs) {
                    setApplyPhase("timeout");
                    return;
                }
                timerRef.current = window.setTimeout(() => void tick(), pollIntervalMs);
            };
            timerRef.current = window.setTimeout(() => void tick(), 0);
        },
        [onApplied, pollIntervalMs, pollTimeoutMs],
    );

    function validateFields(): FieldName | null {
        const next: Partial<Record<FieldName, string>> = {};
        let first: FieldName | null = null;
        if (address.trim() === "") {
            next.url_base = t("setup.addressRequired");
            first = "url_base";
        }
        if (modelName.trim() === "") {
            next.model = t("setup.modelRequired");
            first = first ?? "model";
        }
        setFieldErrors(next);
        if (first !== null) focusField(first);
        return first;
    }

    function candidateBody(): CandidateBody {
        const key = apiKey.trim();
        return {
            url_base: address.trim(),
            model: modelName.trim(),
            ...(key !== "" ? { api_key: key } : {}),
        };
    }

    async function runTest() {
        if (testPhase.kind === "testing") return;
        const invalid = validateFields();
        if (invalid !== null) return;
        setApplyError(null);
        setTestPhase({ kind: "testing" });
        try {
            const result = await testInstanceModel(candidateBody());
            setTestPhase({ kind: "result", state: result.state });
        } catch (failure) {
            let key: TranslationKey = "setup.testFailed";
            if (failure instanceof ApiError) {
                if (failure.status === 403) key = "setup.forbidden";
                else if (failure.code === "managed_mode_required") key = "setup.managedRequired";
            }
            setTestPhase({ kind: "failed", key });
        }
    }

    async function runSave() {
        if (applyPhase === "saving" || applyPhase === "applying" || applyPhase === "timeout") return;
        if (testPhase.kind === "testing") return;
        const invalid = validateFields();
        if (invalid !== null) return;
        setApplyError(null);
        setRevertReason(null);
        setApplyPhase("saving");
        const body = candidateBody();
        try {
            const response = await saveInstanceModel(body);
            const generation = response.reload.generation;
            generationRef.current = generation;
            if (response.reload.state === "applied") {
                setApplyPhase("applied");
                setAppliedHasKey(modelConfigured(response));
                onApplied(response);
                return;
            }
            if (response.reload.state === "reverted") {
                setApplyPhase("reverted");
                setRevertReason(response.reload.reason?.trim() || null);
                return;
            }
            setApplyPhase("applying");
            startPolling(generation);
        } catch (failure) {
            if (!(failure instanceof ApiError)) {
                setApplyPhase("failed");
                setApplyError("setup.saveFailed");
                return;
            }
            const details = (failure.details ?? {}) as Record<string, unknown>;
            if (failure.code === "read_only_field") {
                const field = asFieldName(details["field"]);
                const source = typeof details["source"] === "string" ? details["source"] : "default";
                if (field !== null) {
                    setServerReadOnly((current) => ({ ...current, [field]: source }));
                    setFieldErrors((current) => ({
                        ...current,
                        [field]: t("setup.readOnlyField", {
                            field: fieldLabel(field),
                            source: sourceLabel(source),
                        }),
                    }));
                    setApplyPhase("idle");
                    return;
                }
            }
            if (failure.code === "validation_error") {
                const field = asFieldName(details["field"]);
                if (field !== null) {
                    const key: TranslationKey =
                        field === "url_base"
                            ? "setup.validationAddress"
                            : field === "model"
                              ? "setup.validationModel"
                              : "setup.validationKey";
                    setFieldErrors((current) => ({ ...current, [field]: t(key) }));
                    setApplyPhase("idle");
                    focusField(field);
                    return;
                }
                setApplyPhase("failed");
                setApplyError("setup.validationGeneric");
                return;
            }
            setApplyPhase("failed");
            if (failure.code === "reload_in_progress") {
                setApplyError("setup.reloadInProgress");
            } else if (failure.code === "managed_mode_required") {
                setApplyError("setup.managedRequired");
            } else if (failure.status === 403) {
                setApplyError("setup.forbidden");
            } else {
                setApplyError("setup.saveFailed");
            }
        }
    }

    function retryPolling() {
        if (generationRef.current === 0) return;
        setApplyPhase("applying");
        startPolling(generationRef.current);
    }

    const locked = applyPhase === "saving" || applyPhase === "applying" || applyPhase === "timeout";
    const addressSource = readOnlySource("url_base");
    const modelSource = readOnlySource("model");
    const keySource = readOnlySource("api_key");
    const hasSavedKey = model.saved.has_key || model.effective.has_key;
    const errorFor = (field: FieldName): string | undefined => fieldErrors[field];

    return (
        <SofaCard padding="lg" className="poph-setup">
            <div className="poph-setup__head">
                <span className="poph-setup__icon" aria-hidden="true">
                    <IconKey size={18} />
                </span>
                <div className="poph-setup__heading">
                    <h2 className="poph-setup__title">{t("setup.connectTitle")}</h2>
                    <p className="poph-setup__subtitle">{t("setup.connectSubtitle")}</p>
                </div>
            </div>

            <form
                className="poph-setup__form"
                onSubmit={(event) => {
                    event.preventDefault();
                    void runSave();
                }}
                noValidate
                aria-busy={locked || undefined}
            >
                <SofaField
                    label={t("setup.addressLabel")}
                    hint={
                        addressSource !== null
                            ? t("setup.addressReadOnly", { source: sourceLabel(addressSource) })
                            : t("setup.addressHint")
                    }
                    error={errorFor("url_base")}
                    required
                    htmlFor="poph-setup-address"
                >
                    {(control) => (
                        <SofaInput
                            {...fieldProps(control)}
                            type="url"
                            value={address}
                            disabled={locked || addressSource !== null}
                            aria-disabled={locked || addressSource !== null || undefined}
                            autoComplete="off"
                            spellCheck={false}
                            placeholder="https://openrouter.ai/api/v1"
                            onChange={(event) => {
                                setAddress(event.target.value);
                                setFieldErrors((current) => ({ ...current, url_base: undefined }));
                            }}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={t("setup.modelLabel")}
                    hint={
                        modelSource !== null
                            ? t("setup.modelReadOnly", { source: sourceLabel(modelSource) })
                            : t("setup.modelHint")
                    }
                    error={errorFor("model")}
                    required
                    htmlFor="poph-setup-model"
                >
                    {(control) => (
                        <SofaInput
                            {...fieldProps(control)}
                            type="text"
                            value={modelName}
                            disabled={locked || modelSource !== null}
                            aria-disabled={locked || modelSource !== null || undefined}
                            autoComplete="off"
                            spellCheck={false}
                            onChange={(event) => {
                                setModelName(event.target.value);
                                setFieldErrors((current) => ({ ...current, model: undefined }));
                            }}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={t("setup.keyLabel")}
                    hint={keySource !== null ? t("setup.keyReadOnly") : t("setup.keyHint")}
                    error={errorFor("api_key")}
                    htmlFor="poph-setup-key"
                >
                    {(control) => (
                        <div className="poph-setup__secret">
                            <SofaInput
                                {...fieldProps(control)}
                                type={showKey ? "text" : "password"}
                                value={apiKey}
                                disabled={locked || keySource !== null}
                                aria-disabled={locked || keySource !== null || undefined}
                                autoComplete="off"
                                spellCheck={false}
                                placeholder={
                                    hasSavedKey ? t("setup.keySavedPlaceholder") : t("setup.keyOptional")
                                }
                                onChange={(event) => {
                                    setApiKey(event.target.value);
                                    setFieldErrors((current) => ({ ...current, api_key: undefined }));
                                }}
                            />
                            <SofaIconButton
                                type="button"
                                className="poph-setup__reveal"
                                size={28}
                                label={showKey ? t("setup.hideKey") : t("setup.showKey")}
                                disabled={locked || keySource !== null}
                                aria-disabled={locked || keySource !== null || undefined}
                                onClick={() => setShowKey((current) => !current)}
                            >
                                {showKey ? (
                                    <IconEyeOff size={15} aria-hidden="true" />
                                ) : (
                                    <IconEye size={15} aria-hidden="true" />
                                )}
                            </SofaIconButton>
                        </div>
                    )}
                </SofaField>

                {applyError !== null && <SofaBanner tone="danger">{t(applyError)}</SofaBanner>}

                {testPhase.kind === "testing" && (
                    <SofaBanner tone="info">{t("setup.testing")}</SofaBanner>
                )}

                {testPhase.kind === "result" && (() => {
                    const presentation = TEST_RESULTS[testPhase.state] ?? {
                        key: "setup.testUnknown" as TranslationKey,
                        tone: "danger" as const,
                    };
                    return <SofaBanner tone={presentation.tone}>{t(presentation.key)}</SofaBanner>;
                })()}

                {testPhase.kind === "failed" && (
                    <SofaBanner tone="danger">{t(testPhase.key)}</SofaBanner>
                )}

                {applyPhase === "applying" && (
                    <SofaBanner tone="info">{t("setup.applying")}</SofaBanner>
                )}

                {applyPhase === "applied" && (
                    <SofaBanner tone={appliedHasKey ? "success" : "warn"}>
                        {appliedHasKey ? t("setup.applied") : t("setup.appliedWithoutKey")}
                    </SofaBanner>
                )}

                {applyPhase === "reverted" && (
                    <SofaBanner tone="warn" title={t("setup.revertedTitle")}>
                        {t("setup.revertedBody")}
                        {revertReason !== null && (
                            <span className="poph-setup__reason">
                                {" "}
                                {t("setup.revertedReason", { reason: revertReason })}
                            </span>
                        )}
                    </SofaBanner>
                )}

                {applyPhase === "timeout" && (
                    <SofaBanner
                        tone="danger"
                        title={t("setup.serverNotBack")}
                        action={
                            <SofaButton variant="subtle" onClick={retryPolling}>
                                {t("setup.checkAgain")}
                            </SofaButton>
                        }
                    >
                        {t("setup.serverNotBackBody")}
                    </SofaBanner>
                )}

                <div className="poph-setup__actions">
                    <SofaButton
                        variant="secondary"
                        loading={testPhase.kind === "testing"}
                        disabled={locked || testPhase.kind === "testing"}
                        onClick={() => void runTest()}
                    >
                        {t("setup.testAction")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="submit"
                        loading={applyPhase === "saving"}
                        disabled={locked || testPhase.kind === "testing"}
                    >
                        {applyPhase === "saving" ? t("setup.saving") : t("setup.saveAction")}
                    </SofaButton>
                </div>
            </form>
        </SofaCard>
    );
}
