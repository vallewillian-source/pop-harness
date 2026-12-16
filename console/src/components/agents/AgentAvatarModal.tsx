import {
    useEffect,
    useRef,
    useState,
    type CSSProperties,
    type DragEvent,
    type KeyboardEvent,
} from "react";
import {
    IconCheck,
    IconUpload,
    SofaButton,
    SofaModal,
    initialsFrom,
} from "@sofacoding/sofa-ui";
import type { Agent } from "../../api/agents";
import { deleteAgentAvatar, updateAgent, uploadAgentAvatar } from "../../api/agents";
import {
    invalidateAgentAvatar,
    useAgentAvatarSource,
} from "../../api/agentAvatars";
import { ApiError } from "../../api/client";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { AgentAvatar } from "./AgentAvatar";
import {
    AGENT_AVATAR_COLORS,
    agentRingToken,
    normalizeAgentAvatarColor,
    type AgentAvatarColorKey,
} from "./agentAvatarColors";
import { readableSize } from "./files/format";
import {
    AVATAR_IMAGE_ACCEPT,
    AvatarImageError,
    prepareAvatarImage,
    type AvatarImageProblem,
    type PreparedAvatarImage,
} from "./imagePrepare";
import "../../styles/agent-avatar-modal.css";

export type AgentAvatarModalProps = {
    orgId: string;
    agent: Agent;
    open: boolean;
    onClose: () => void;
    onSaved: (agent: Agent) => void;
};

const IMAGE_ERROR_KEYS: Record<AvatarImageProblem, TranslationKey> = {
    empty: "agentAvatar.imageEmptyError",
    type: "agentAvatar.imageTypeError",
    size: "agentAvatar.imageSizeError",
};

function revokeStagedUrl(staged: PreparedAvatarImage | null): void {
    if (staged === null || staged.previewUrl === "") return;
    try {
        URL.revokeObjectURL(staged.previewUrl);
    } catch {
        return;
    }
}

export function AgentAvatarModal({ orgId, agent, open, onClose, onSaved }: AgentAvatarModalProps) {
    const { translate: t } = useI18n();
    const savedColor = normalizeAgentAvatarColor(agent.avatar_border_color);
    const savedVersion = agent.avatar_version ?? null;
    const [staged, setStaged] = useState<PreparedAvatarImage | null>(null);
    const [stagedRemoval, setStagedRemoval] = useState(false);
    const [color, setColor] = useState<AgentAvatarColorKey>(savedColor);
    const [dragOver, setDragOver] = useState(false);
    const [imageProblem, setImageProblem] = useState<AvatarImageProblem | null>(null);
    const [saveError, setSaveError] = useState("");
    const [saving, setSaving] = useState(false);
    const stagedRef = useRef<PreparedAvatarImage | null>(null);
    const inputRef = useRef<HTMLInputElement | null>(null);
    const swatchRefs = useRef<Array<HTMLButtonElement | null>>([]);

    const cachedSrc = useAgentAvatarSource(
        orgId,
        agent.id,
        staged !== null || stagedRemoval ? null : savedVersion,
    );
    const previewSrc =
        staged !== null
            ? staged.previewUrl === ""
                ? null
                : staged.previewUrl
            : stagedRemoval
              ? null
              : cachedSrc;
    const hasSavedPhoto = !stagedRemoval && savedVersion !== null;
    const colorChanged = color !== savedColor;
    const isDirty = staged !== null || stagedRemoval || colorChanged;

    useEffect(() => {
        if (!open) return;
        revokeStagedUrl(stagedRef.current);
        stagedRef.current = null;
        setStaged(null);
        setStagedRemoval(false);
        setColor(normalizeAgentAvatarColor(agent.avatar_border_color));
        setDragOver(false);
        setImageProblem(null);
        setSaveError("");
        setSaving(false);
    }, [open, agent.id, agent.avatar_border_color, agent.avatar_version]);

    useEffect(() => {
        return () => {
            revokeStagedUrl(stagedRef.current);
            stagedRef.current = null;
        };
    }, []);

    const close = () => {
        revokeStagedUrl(stagedRef.current);
        stagedRef.current = null;
        setStaged(null);
        onClose();
    };

    const openPicker = () => {
        if (saving) return;
        inputRef.current?.click();
    };

    const acceptFile = async (file: File | null) => {
        if (file === null || saving) return;
        setSaveError("");
        try {
            const prepared = await prepareAvatarImage(file);
            revokeStagedUrl(stagedRef.current);
            stagedRef.current = prepared;
            setStaged(prepared);
            setStagedRemoval(false);
            setImageProblem(null);
        } catch (failure) {
            setImageProblem(failure instanceof AvatarImageError ? failure.problem : "type");
        }
    };

    const removePhoto = () => {
        if (saving) return;
        revokeStagedUrl(stagedRef.current);
        stagedRef.current = null;
        setStaged(null);
        if (savedVersion !== null) setStagedRemoval(true);
        setImageProblem(null);
        setSaveError("");
    };

    const onDragEnter = (event: DragEvent) => {
        event.preventDefault();
        setDragOver(true);
    };

    const onDragLeave = (event: DragEvent) => {
        if (event.currentTarget.contains(event.relatedTarget as Node | null)) return;
        setDragOver(false);
    };

    const onDrop = (event: DragEvent) => {
        event.preventDefault();
        setDragOver(false);
        void acceptFile(event.dataTransfer.files?.[0] ?? null);
    };

    const selectSwatch = (index: number, focus: boolean) => {
        const meta = AGENT_AVATAR_COLORS[index];
        if (meta === undefined) return;
        setColor(meta.key);
        if (focus) swatchRefs.current[index]?.focus();
    };

    const onSwatchKeyDown = (event: KeyboardEvent, index: number) => {
        const total = AGENT_AVATAR_COLORS.length;
        let next: number | null = null;
        if (event.key === "ArrowRight" || event.key === "ArrowDown") {
            next = (index + 1) % total;
        } else if (event.key === "ArrowLeft" || event.key === "ArrowUp") {
            next = (index - 1 + total) % total;
        } else if (event.key === "Home") {
            next = 0;
        } else if (event.key === "End") {
            next = total - 1;
        }
        if (next === null) return;
        event.preventDefault();
        selectSwatch(next, true);
    };

    const save = async () => {
        if (saving || !isDirty || imageProblem !== null) return;
        setSaving(true);
        setSaveError("");
        try {
            let updated: Agent;
            if (staged !== null) {
                const file =
                    staged.blob instanceof File
                        ? staged.blob
                        : new File([staged.blob], staged.name, { type: staged.type });
                updated = await uploadAgentAvatar(orgId, agent.id, file, {
                    version: agent.version,
                    ...(colorChanged ? { borderColor: color } : {}),
                });
            } else if (stagedRemoval) {
                const afterDelete = await deleteAgentAvatar(orgId, agent.id, agent.version);
                updated = colorChanged
                    ? await updateAgent(orgId, agent.id, afterDelete.version, {
                          avatar_border_color: color,
                      })
                    : afterDelete;
            } else {
                updated = await updateAgent(orgId, agent.id, agent.version, {
                    avatar_border_color: color,
                });
            }
            invalidateAgentAvatar(orgId, agent.id);
            revokeStagedUrl(stagedRef.current);
            stagedRef.current = null;
            setStaged(null);
            onSaved(updated);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412) {
                setSaveError(t("agentAvatar.saveErrorConflict"));
            } else {
                setSaveError(
                    t("agentAvatar.saveErrorGeneric", {
                        message: failure instanceof Error ? failure.message : "",
                    }),
                );
            }
        } finally {
            setSaving(false);
        }
    };

    const selectedMeta = AGENT_AVATAR_COLORS.find((meta) => meta.key === color) ?? AGENT_AVATAR_COLORS[0];
    const showActionBar = staged !== null || hasSavedPhoto || stagedRemoval;
    const fileMeta =
        staged !== null
            ? t("agentAvatar.imageFileMeta", { name: staged.name, size: readableSize(staged.size) })
            : stagedRemoval
              ? t("agentAvatar.stagedRemovalNote")
              : t("agentAvatar.currentImage");

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next && !saving) close();
            }}
            title={t("agentAvatar.modalTitle")}
            description={t("agentAvatar.modalDescription", { name: agent.name })}
            closeLabel={t("agentAvatar.closeLabel")}
            size="sm"
            id="poph-agent-avatar-modal"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={saving} onClick={close}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        loading={saving}
                        disabled={!isDirty || imageProblem !== null}
                        onClick={() => void save()}
                    >
                        {t("agentAvatar.save")}
                    </SofaButton>
                </>
            }
        >
            <div
                className="poph-aam"
                style={{ "--poph-hero-ring": agentRingToken(color) } as CSSProperties}
            >
                <section className="poph-aam__stage" aria-label={t("agentAvatar.previewLabel")}>
                    <div className="poph-aam__hero" aria-hidden="true">
                        <div className="poph-aam__hero-face">
                            {previewSrc !== null ? (
                                <img src={previewSrc} alt="" />
                            ) : (
                                <span className="poph-aam__hero-initials">
                                    {initialsFrom(agent.name)}
                                </span>
                            )}
                        </div>
                    </div>
                    <div className="poph-aam__context">
                        <p className="poph-aam__name">{agent.name}</p>
                        <p className="poph-aam__pill">
                            <span className="poph-aam__pill-dot" aria-hidden="true" />
                            {selectedMeta !== undefined ? t(selectedMeta.labelKey) : ""}
                        </p>
                        <div className="poph-aam__minis">
                            <AgentAvatar name={agent.name} size={32} src={previewSrc} borderColor={color} />
                            <AgentAvatar name={agent.name} size={24} src={previewSrc} borderColor={color} />
                            <p className="poph-aam__minis-label">{t("agentAvatar.contextPreview")}</p>
                        </div>
                    </div>
                </section>

                <section className="poph-aam__section" aria-labelledby="poph-aam-image-label">
                    <h3 className="poph-aam__label" id="poph-aam-image-label">
                        {t("agentAvatar.imageSection")}
                    </h3>
                    {showActionBar ? (
                        <div className="poph-aam__actionbar">
                            <p className="poph-aam__file-meta">{fileMeta}</p>
                            <SofaButton variant="subtle" size="sm" disabled={saving} onClick={openPicker}>
                                {t("agentAvatar.changeImage")}
                            </SofaButton>
                            {!stagedRemoval && (
                                <SofaButton variant="danger" size="sm" disabled={saving} onClick={removePhoto}>
                                    {t("agentAvatar.removeImage")}
                                </SofaButton>
                            )}
                        </div>
                    ) : (
                        <div
                            className={`poph-aam__dropzone${dragOver ? " poph-aam__dropzone--drag" : ""}`}
                            role="button"
                            tabIndex={0}
                            aria-label={dragOver ? t("agentAvatar.dropzoneDrag") : t("agentAvatar.dropzoneTitle")}
                            onClick={openPicker}
                            onKeyDown={(event) => {
                                if (event.key === "Enter" || event.key === " ") {
                                    event.preventDefault();
                                    openPicker();
                                }
                            }}
                            onDragEnter={onDragEnter}
                            onDragOver={onDragEnter}
                            onDragLeave={onDragLeave}
                            onDrop={onDrop}
                        >
                            <IconUpload size={20} aria-hidden="true" />
                            <p className="poph-aam__dropzone-title">
                                {dragOver ? t("agentAvatar.dropzoneDrag") : t("agentAvatar.dropzoneTitle")}
                            </p>
                            <p className="poph-aam__dropzone-hint">{t("agentAvatar.dropzoneHint")}</p>
                        </div>
                    )}
                    <input
                        ref={inputRef}
                        type="file"
                        accept={AVATAR_IMAGE_ACCEPT}
                        aria-label={t("agentAvatar.imageSection")}
                        hidden
                        onChange={(event) => {
                            const input = event.currentTarget;
                            void acceptFile(input.files?.[0] ?? null);
                            input.value = "";
                        }}
                    />
                    {imageProblem !== null && (
                        <p className="poph-aam__error" role="alert">
                            {t(IMAGE_ERROR_KEYS[imageProblem])}
                        </p>
                    )}
                </section>

                <section className="poph-aam__section" aria-labelledby="poph-aam-color-label">
                    <div className="poph-aam__section-head">
                        <h3 className="poph-aam__label" id="poph-aam-color-label">
                            {t("agentAvatar.borderColorSection")}
                        </h3>
                        <span className="poph-aam__label-value">
                            {selectedMeta !== undefined ? t(selectedMeta.labelKey) : ""}
                        </span>
                    </div>
                    <div
                        className="poph-aam__swatches"
                        role="radiogroup"
                        aria-label={t("agentAvatar.colorPickerLabel")}
                    >
                        {AGENT_AVATAR_COLORS.map((meta, index) => {
                            const checked = meta.key === color;
                            return (
                                <button
                                    key={meta.key}
                                    ref={(node) => {
                                        swatchRefs.current[index] = node;
                                    }}
                                    type="button"
                                    role="radio"
                                    aria-checked={checked}
                                    aria-label={t(meta.labelKey)}
                                    title={t(meta.labelKey)}
                                    tabIndex={checked ? 0 : -1}
                                    className="poph-aam__swatch"
                                    style={{ "--poph-swatch": agentRingToken(meta.key) } as CSSProperties}
                                    onClick={() => selectSwatch(index, false)}
                                    onKeyDown={(event) => onSwatchKeyDown(event, index)}
                                >
                                    <IconCheck size={14} aria-hidden="true" />
                                </button>
                            );
                        })}
                    </div>
                </section>

                {saveError !== "" && (
                    <p className="poph-aam__error" role="alert">
                        {saveError}
                    </p>
                )}
            </div>
        </SofaModal>
    );
}
