import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaField,
    SofaInput,
    SofaModal,
    SofaSelect,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import {
    LIMIT_ITEM_CONTENT,
    LIMIT_ITEM_TITLE,
    createItem,
    listItems,
    readTags,
    updateItem,
    writeTags,
    type KnowledgeItem,
} from "../../../api/knowledge";
import { useI18n } from "../../../i18n";

export type SnippetDialogProps = {
    orgId: string;
    groupId: string | null;
    open: boolean;
    item: KnowledgeItem | null;
    onClose: () => void;
    onSaved: (item: KnowledgeItem) => void;
};

type Errors = { title?: string; content?: string; order?: string };

const FIELDS: Record<string, keyof Errors> = {
    title: "title",
    titulo: "title",
    content: "content",
    conteudo: "content",
    position: "order",
    ordem: "order",
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function SnippetDialog({
    orgId,
    groupId,
    open,
    item,
    onClose,
    onSaved,
}: SnippetDialogProps) {
    const { translate: t } = useI18n();
    const editing = item !== null;
    const [title, setTitle] = useState("");
    const [content, setContent] = useState("");
    const [tags, setTags] = useState("");
    const [position, setPosition] = useState("0");
    const [status, setStatus] = useState("active");
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Errors>({});
    const [errorGeneral, setErrorGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!open) return;
        setTitle(item?.title ?? "");
        setContent(item?.content ?? "");
        setTags(writeTags(item?.tags ?? []));
        setPosition(String(item?.position ?? 0));
        setStatus(item?.status ?? "active");
        setVersion(item?.version ?? 0);
        setErrors({});
        setErrorGeneral(null);
        setConflict(null);
        setSending(false);
    }, [open, item]);

    const characters = content.trim().length;

    function validate(): Errors {
        const fresh: Errors = {};
        if (title.trim() === "") {
            fresh.title = t("agentKnowledgeTab.titleRequired");
        } else if (title.trim().length > LIMIT_ITEM_TITLE) {
            fresh.title = t("agentKnowledgeTab.titleTooLong", { limit: LIMIT_ITEM_TITLE });
        }
        if (content.trim() === "") {
            fresh.content = t("agentKnowledgeTab.contentRequired");
        } else if (characters > LIMIT_ITEM_CONTENT) {
            fresh.content = t("agentKnowledgeTab.contentTooLong", {
                limit: LIMIT_ITEM_CONTENT,
                count: characters,
            });
        }
        if (position.trim() !== "" && !Number.isInteger(Number(position))) {
            fresh.order = t("agentKnowledgeTab.orderInvalid");
        }
        return fresh;
    }

    function showApiError(failure: ApiError) {
        const details = failure.details as Record<string, unknown> | null | undefined;
        const field = typeof details?.["field"] === "string" ? details["field"] : undefined;
        const reason =
            typeof details?.["reason"] === "string" ? details["reason"] : failure.message;
        const target = field === undefined ? undefined : FIELDS[field];
        if (target !== undefined) {
            setErrors({ [target]: reason });
            return;
        }
        setErrorGeneral(
            t("agentKnowledgeTab.apiError", { message: failure.message, code: failure.code }),
        );
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        if (groupId === null) return;
        const fresh = validate();
        setErrors(fresh);
        setErrorGeneral(null);
        setConflict(null);
        if (Object.keys(fresh).length > 0) return;

        const order = position.trim() === "" ? 0 : Number(position);
        setSending(true);
        try {
            if (item === null) {
                const created = await createItem(orgId, groupId, {
                    title: title.trim(),
                    content,
                    tags: readTags(tags),
                    position: order,
                });
                onSaved(created);
                onClose();
                return;
            }
            const changed = await updateItem(orgId, groupId, item.id, version, {
                title: title.trim(),
                content,
                tags: readTags(tags),
                position: order,
                status,
            });
            onSaved(changed);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412 && item !== null) {
                let current: number | undefined;
                try {
                    const items = await listItems(orgId, groupId);
                    current = items.find((candidate) => candidate.id === item.id)?.version;
                } catch {
                    current = undefined;
                }
                if (typeof current === "number") setVersion(current);
                setConflict(
                    typeof current === "number"
                        ? t("agentKnowledgeTab.conflictVersion", { version: current })
                        : t("agentKnowledgeTab.conflict"),
                );
                return;
            }
            if (failure instanceof ApiError) {
                showApiError(failure);
                return;
            }
            setErrorGeneral(t("agentKnowledgeTab.saveUnexpected"));
        } finally {
            setSending(false);
        }
    }

    return (
        <SofaModal
            open={open}
            onOpenChange={(next) => {
                if (!next && !sending) onClose();
            }}
            title={
                editing
                    ? t("agentKnowledgeTab.snippetEditTitle")
                    : t("agentKnowledgeTab.snippetNewTitle")
            }
            description={
                editing
                    ? t("agentKnowledgeTab.snippetEditDescription")
                    : t("agentKnowledgeTab.snippetNewDescription")
            }
            closeLabel={t("agentKnowledgeTab.snippetClose")}
            size="lg"
            id="poph-trecho-form"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={sending} onClick={onClose}>
                        {t("common.cancel")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        type="button"
                        loading={sending}
                        onClick={() => void save()}
                    >
                        {editing
                            ? t("agentKnowledgeTab.snippetSave")
                            : t("agentKnowledgeTab.snippetCreate")}
                    </SofaButton>
                </>
            }
        >
            <form
                className="poph-knw__form"
                onSubmit={(event) => void save(event)}
                noValidate
            >
                {conflict !== null && (
                    <SofaBanner tone="warn" title={t("agentKnowledgeTab.conflictTitle")}>
                        {conflict}
                    </SofaBanner>
                )}
                {errorGeneral !== null && (
                    <SofaBanner tone="danger" title={t("agentKnowledgeTab.saveFailed")}>
                        {errorGeneral}
                    </SofaBanner>
                )}

                <SofaField
                    label={t("agentKnowledgeTab.fieldTitle")}
                    hint={t("agentKnowledgeTab.fieldTitleHint", { limit: LIMIT_ITEM_TITLE })}
                    error={errors.title}
                    required
                    htmlFor="poph-trecho-titulo"
                >
                    {(control) => (
                        <SofaInput
                            {...withoutDescribedBy(control)}
                            value={title}
                            autoComplete="off"
                            onChange={(event) => setTitle(event.target.value)}
                        />
                    )}
                </SofaField>

                <SofaField
                    label={t("agentKnowledgeTab.fieldContent")}
                    error={errors.content}
                    required
                    htmlFor="poph-trecho-conteudo"
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={content}
                            rows={9}
                            onChange={(event) => setContent(event.target.value)}
                        />
                    )}
                </SofaField>

                <p
                    className={
                        characters > LIMIT_ITEM_CONTENT
                            ? "poph-knw__counter poph-knw__counter--over"
                            : "poph-knw__counter"
                    }
                    aria-live="polite"
                >
                    {t("agentKnowledgeTab.counter", {
                        count: characters,
                        limit: LIMIT_ITEM_CONTENT,
                    })}
                </p>

                <div className="poph-knw__form-row">
                    <SofaField
                        label={t("agentKnowledgeTab.fieldTags")}
                        hint={t("agentKnowledgeTab.fieldTagsHint")}
                        htmlFor="poph-trecho-tags"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={tags}
                                autoComplete="off"
                                onChange={(event) => setTags(event.target.value)}
                            />
                        )}
                    </SofaField>
                    <SofaField
                        label={t("agentKnowledgeTab.fieldPosition")}
                        hint={t("agentKnowledgeTab.fieldPositionHint")}
                        error={errors.order}
                        htmlFor="poph-trecho-ordem"
                    >
                        {(control) => (
                            <SofaInput
                                {...withoutDescribedBy(control)}
                                value={position}
                                inputMode="numeric"
                                onChange={(event) => setPosition(event.target.value)}
                            />
                        )}
                    </SofaField>
                </div>

                {editing && (
                    <SofaField
                        label={t("agentKnowledgeTab.fieldStatus")}
                        htmlFor="poph-trecho-situacao"
                    >
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={status}
                                onChange={(event) => setStatus(event.target.value)}
                            >
                                <option value="active">
                                    {t("agentKnowledgeTab.statusActive")}
                                </option>
                                <option value="inactive">
                                    {t("agentKnowledgeTab.statusInactive")}
                                </option>
                                <option value="archived">
                                    {t("agentKnowledgeTab.statusArchived")}
                                </option>
                            </SofaSelect>
                        )}
                    </SofaField>
                )}
            </form>
        </SofaModal>
    );
}
