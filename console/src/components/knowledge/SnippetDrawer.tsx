import { useEffect, useState, type FormEvent } from "react";
import {
    SofaBanner,
    SofaButton,
    SofaDrawer,
    SofaField,
    SofaInput,
    SofaSelect,
    SofaTextarea,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    LIMIT_ITEM_CONTENT,
    LIMIT_ITEM_TITLE,
    createItem,
    listItems,
    readTags,
    updateItem,
    writeTags,
    type KnowledgeGroup,
    type KnowledgeItem,
} from "../../api/knowledge";
import { useI18n } from "../../i18n";

export type SnippetDrawerProps = {
    orgId: string;
    groups: KnowledgeGroup[];
    open: boolean;
    groupId: string | null;
    item: KnowledgeItem | null;
    initialTitle?: string;
    advanced: boolean;
    onClose: () => void;
    onSaved: (groupId: string, item: KnowledgeItem) => void;
};

type Errors = { title?: string; content?: string; order?: string; group?: string };

const FIELDS: Record<string, keyof Errors> = {
    title: "title",
    titulo: "title",
    content: "content",
    conteudo: "content",
    position: "order",
    ordem: "order",
    group: "group",
    group_id: "group",
};

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

export function SnippetDrawer({
    orgId,
    groups,
    open,
    groupId,
    item,
    initialTitle,
    advanced,
    onClose,
    onSaved,
}: SnippetDrawerProps) {
    const { translate: t } = useI18n();
    const editing = item !== null;
    const [group, setGroup] = useState(groupId ?? "");
    const [title, setTitle] = useState("");
    const [content, setContent] = useState("");
    const [tags, setTags] = useState("");
    const [position, setPosition] = useState("0");
    const [status, setStatus] = useState("active");
    const [version, setVersion] = useState(0);
    const [errors, setErrors] = useState<Errors>({});
    const [general, setGeneral] = useState<string | null>(null);
    const [conflict, setConflict] = useState<string | null>(null);
    const [sending, setSending] = useState(false);

    useEffect(() => {
        if (!open) return;
        setGroup(item?.group_id ?? groupId ?? groups[0]?.id ?? "");
        setTitle(item?.title ?? initialTitle ?? "");
        setContent(item?.content ?? "");
        setTags(writeTags(item?.tags ?? []));
        setPosition(String(item?.position ?? 0));
        setStatus(item?.status ?? "active");
        setVersion(item?.version ?? 0);
        setErrors({});
        setGeneral(null);
        setConflict(null);
        setSending(false);
    }, [open, item, groupId, initialTitle]);

    const characters = content.trim().length;

    function validate(): Errors {
        const fresh: Errors = {};
        if (group === "") fresh.group = t("agentKnowledgeTab.groupNameRequired");
        if (title.trim() === "") {
            fresh.title = t("agentKnowledgeTab.titleRequired");
        } else if (title.trim().length > LIMIT_ITEM_TITLE) {
            fresh.title = t("agentKnowledgeTab.titleTooLong", {
                limit: LIMIT_ITEM_TITLE,
            });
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
        setGeneral(
            t("agentKnowledgeTab.apiError", {
                message: failure.message,
                code: failure.code,
            }),
        );
    }

    async function save(event?: FormEvent) {
        event?.preventDefault();
        const fresh = validate();
        setErrors(fresh);
        setGeneral(null);
        setConflict(null);
        if (Object.keys(fresh).length > 0) return;

        const order = position.trim() === "" ? 0 : Number(position);
        setSending(true);
        try {
            if (item === null) {
                const created = await createItem(orgId, group, {
                    title: title.trim(),
                    content,
                    tags: readTags(tags),
                    position: order,
                });
                onSaved(group, created);
                onClose();
                return;
            }
            const changed = await updateItem(orgId, item.group_id, item.id, version, {
                title: title.trim(),
                content,
                tags: readTags(tags),
                position: order,
                status,
            });
            onSaved(item.group_id, changed);
            onClose();
        } catch (failure) {
            if (failure instanceof ApiError && failure.status === 412 && item !== null) {
                let current: number | undefined;
                try {
                    const items = await listItems(orgId, item.group_id);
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
            setGeneral(t("agentKnowledgeTab.saveUnexpected"));
        } finally {
            setSending(false);
        }
    }

    return (
        <SofaDrawer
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
                    ? t("library.snippetEditDescription")
                    : t("library.snippetNewDescription")
            }
            closeLabel={t("knowledge.itemFormClose")}
            size="lg"
            className="poph-klib-drawer"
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
                            ? t("library.saveChanges")
                            : t("agentKnowledgeTab.snippetCreate")}
                    </SofaButton>
                </>
            }
        >
            <form className="poph-klib-form" onSubmit={(event) => void save(event)} noValidate>
                {editing && advanced && item !== null && (
                    <SofaBanner
                        tone="info"
                        title={t("library.snippetVersion", {
                            id: item.id,
                            version,
                            group:
                                groups.find((entry) => entry.id === item.group_id)
                                    ?.name ?? "",
                        })}
                    />
                )}
                {conflict !== null && (
                    <SofaBanner tone="warn" title={t("agentKnowledgeTab.conflictTitle")}>
                        {conflict}
                    </SofaBanner>
                )}
                {general !== null && (
                    <SofaBanner tone="danger" title={t("agentKnowledgeTab.saveFailed")}>
                        {general}
                    </SofaBanner>
                )}

                {!editing && (
                    <SofaField
                        label={t("agentKnowledgeTab.uploadDestination")}
                        error={errors.group}
                        required
                        htmlFor="poph-klib-trecho-grupo"
                    >
                        {(control) => (
                            <SofaSelect
                                {...withoutDescribedBy(control)}
                                value={group}
                                onChange={(event) => setGroup(event.target.value)}
                            >
                                {groups.map((entry) => (
                                    <option key={entry.id} value={entry.id}>
                                        {entry.name}
                                    </option>
                                ))}
                            </SofaSelect>
                        )}
                    </SofaField>
                )}

                <SofaField
                    label={t("agentKnowledgeTab.fieldTitle")}
                    hint={t("agentKnowledgeTab.fieldTitleHint", {
                        limit: LIMIT_ITEM_TITLE,
                    })}
                    error={errors.title}
                    required
                    htmlFor="poph-klib-trecho-titulo"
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
                    htmlFor="poph-klib-trecho-conteudo"
                >
                    {(control) => (
                        <SofaTextarea
                            {...withoutDescribedBy(control)}
                            value={content}
                            rows={advanced ? 9 : 8}
                            onChange={(event) => setContent(event.target.value)}
                        />
                    )}
                </SofaField>

                <p
                    className={
                        characters > LIMIT_ITEM_CONTENT
                            ? "poph-klib-counter poph-klib-counter--over"
                            : "poph-klib-counter"
                    }
                    aria-live="polite"
                >
                    {t("agentKnowledgeTab.counter", {
                        count: characters,
                        limit: LIMIT_ITEM_CONTENT,
                    })}
                </p>

                {advanced && (
                    <div className="poph-klib-form__row">
                        <SofaField
                            label={t("agentKnowledgeTab.fieldTags")}
                            hint={t("agentKnowledgeTab.fieldTagsHint")}
                            htmlFor="poph-klib-trecho-tags"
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
                            htmlFor="poph-klib-trecho-ordem"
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
                )}

                {editing && (
                    <SofaField
                        label={t("agentKnowledgeTab.fieldStatus")}
                        hint={t("knowledge.itemStatusHint")}
                        htmlFor="poph-klib-trecho-situacao"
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
        </SofaDrawer>
    );
}
