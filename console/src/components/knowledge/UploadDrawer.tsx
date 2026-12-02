import { useEffect, useRef, useState } from "react";
import {
    IconUpload,
    SofaBanner,
    SofaButton,
    SofaCheckbox,
    SofaDrawer,
    SofaField,
    SofaProgress,
    SofaSelect,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import { LIMIT_FILE_BYTES } from "../../api/files";
import type { Agente } from "../../api/agents";
import {
    LIMIT_ITEM_CONTENT,
    createGroup,
    createItem,
    linkGroup,
    type KnowledgeGroup,
} from "../../api/knowledge";
import { useI18n } from "../../i18n";
import { formatNumber } from "../../i18n/format";
import {
    fileBaseName,
    sizeLabel,
    snippetTitle,
    splitText,
} from "../agents/knowledge/format";

type EntryState = "pending" | "reading" | "saving" | "ready" | "failed";

type Entry = {
    id: string;
    name: string;
    size: number;
    state: EntryState;
    snippets: number;
    saved: number;
    groupId: string | null;
    file: File;
    chunks: string[];
    reason?: string;
};

export type UploadDrawerProps = {
    orgId: string;
    open: boolean;
    groups: KnowledgeGroup[];
    agents: Agente[];
    defaultGroupId: string | null;
    onClose: () => void;
    onUploaded: (groupId: string | null, warning: string | null) => void;
};

const SUPPORTED = [".txt", ".md"];
const ACCEPT = ".txt,.md,text/plain,text/markdown";

function withoutDescribedBy(control: SofaFieldControlProps) {
    const { describedBy, ...rest } = control;
    return { ...rest, "aria-describedby": describedBy };
}

function readableReason(failure: unknown): string {
    if (failure instanceof ApiError) return failure.message;
    if (failure instanceof Error) return failure.message;
    return String(failure);
}

function progressOf(entry: Entry): number {
    if (entry.state === "ready" || entry.state === "failed") return 100;
    if (entry.chunks.length === 0) return 0;
    return Math.round((entry.saved / entry.chunks.length) * 100);
}

export function UploadDrawer({
    orgId,
    open,
    groups,
    agents,
    defaultGroupId,
    onClose,
    onUploaded,
}: UploadDrawerProps) {
    const { translate: t } = useI18n();
    const inputRef = useRef<HTMLInputElement | null>(null);
    const [entries, setEntries] = useState<Entry[]>([]);
    const [destination, setDestination] = useState("");
    const [selected, setSelected] = useState<string[]>([]);
    const [dragging, setDragging] = useState(false);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (!open) return;
        setEntries([]);
        setDestination(defaultGroupId ?? "");
        const group = groups.find((entry) => entry.id === defaultGroupId);
        setSelected(group?.agents ?? []);
        setDragging(false);
        setBusy(false);
    }, [open, defaultGroupId]);

    const destinationGroup = groups.find((entry) => entry.id === destination);

    const changeDestination = (value: string) => {
        setDestination(value);
        const group = groups.find((entry) => entry.id === value);
        setSelected(group?.agents ?? []);
    };

    const patch = (id: string, change: Partial<Entry>) => {
        setEntries((current) =>
            current.map((entry) => (entry.id === id ? { ...entry, ...change } : entry)),
        );
    };

    const linkSelected = async (
        groupId: string,
        already: string[],
    ): Promise<string | null> => {
        let warning: string | null = null;
        for (const agentId of selected) {
            if (already.includes(agentId)) continue;
            const notice = await linkGroup(orgId, agentId, groupId);
            warning = warning ?? notice;
        }
        return warning;
    };

    async function store(
        entry: Entry,
    ): Promise<{ groupId: string; warning: string | null } | null> {
        let chunks = entry.chunks;
        if (chunks.length === 0) {
            const lower = entry.name.toLocaleLowerCase();
            if (entry.size === 0) {
                patch(entry.id, {
                    state: "failed",
                    reason: t("agentKnowledgeTab.uploadEmpty"),
                });
                return null;
            }
            if (entry.size > LIMIT_FILE_BYTES) {
                patch(entry.id, {
                    state: "failed",
                    reason: t("agentKnowledgeTab.uploadTooLarge"),
                });
                return null;
            }
            if (!SUPPORTED.some((extension) => lower.endsWith(extension))) {
                patch(entry.id, {
                    state: "failed",
                    reason: t("agentKnowledgeTab.uploadUnsupported"),
                });
                return null;
            }
            patch(entry.id, { state: "reading" });
            let text: string;
            try {
                text = await entry.file.text();
            } catch (failure) {
                patch(entry.id, {
                    state: "failed",
                    reason: readableReason(failure),
                });
                return null;
            }
            chunks = splitText(text, LIMIT_ITEM_CONTENT);
            if (chunks.length === 0) {
                patch(entry.id, {
                    state: "failed",
                    reason: t("agentKnowledgeTab.uploadNoText"),
                });
                return null;
            }
            patch(entry.id, { chunks });
        }

        let groupId = entry.groupId;
        let warning: string | null = null;
        if (groupId === null) {
            if (destination === "") {
                try {
                    const created = await createGroup(orgId, {
                        name: fileBaseName(entry.name).slice(0, 120),
                        description: "",
                    });
                    groupId = created.id;
                    patch(entry.id, { groupId });
                    warning = await linkSelected(created.id, []);
                } catch (failure) {
                    patch(entry.id, {
                        state: "failed",
                        reason: t("agentKnowledgeTab.uploadGroupError", {
                            message: readableReason(failure),
                        }),
                    });
                    return null;
                }
            } else {
                groupId = destination;
                patch(entry.id, { groupId });
                try {
                    warning = await linkSelected(
                        groupId,
                        destinationGroup?.agents ?? [],
                    );
                } catch (failure) {
                    patch(entry.id, {
                        state: "failed",
                        reason: t("agentKnowledgeTab.uploadGroupError", {
                            message: readableReason(failure),
                        }),
                    });
                    return null;
                }
            }
        }

        patch(entry.id, { state: "saving" });
        let saved = entry.saved;
        try {
            for (let index = saved; index < chunks.length; index += 1) {
                const chunk = chunks[index] ?? "";
                const created = await createItem(orgId, groupId, {
                    title: snippetTitle(
                        chunk,
                        fileBaseName(entry.name),
                        index + 1,
                        t,
                    ).slice(0, 200),
                    content: chunk,
                });
                warning = warning ?? created.index_warning ?? null;
                saved = index + 1;
                patch(entry.id, { saved, snippets: saved });
            }
            patch(entry.id, { state: "ready", snippets: chunks.length });
            return { groupId, warning };
        } catch (failure) {
            patch(entry.id, {
                state: "failed",
                reason: t("agentKnowledgeTab.uploadIndexError", {
                    message: readableReason(failure),
                }),
            });
            return null;
        }
    }

    async function receive(list: FileList | null) {
        if (list === null || list.length === 0 || busy) return;
        const files = [...list];
        const added: Entry[] = files.map((file, index) => ({
            id: `${Date.now()}-${index}-${file.name}`,
            name: file.name,
            size: file.size,
            state: "pending",
            snippets: 0,
            saved: 0,
            groupId: null,
            file,
            chunks: [],
        }));
        setEntries((current) => [...current, ...added]);
        setBusy(true);
        let last: { groupId: string; warning: string | null } | null = null;
        for (const entry of added) {
            const result = await store(entry);
            if (result !== null) last = result;
        }
        setBusy(false);
        if (last !== null) onUploaded(last.groupId, last.warning);
    }

    function retry(entry: Entry) {
        if (busy) return;
        patch(entry.id, { state: "pending", reason: undefined });
        setBusy(true);
        void store(entry)
            .then((result) => {
                if (result !== null) onUploaded(result.groupId, result.warning);
            })
            .finally(() => setBusy(false));
    }

    const ready = entries.filter((entry) => entry.state === "ready").length;

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={t("agentKnowledgeTab.uploadTitle")}
            description={t("library.uploadDescription")}
            closeLabel={t("agentKnowledgeTab.uploadClose")}
            size="lg"
            className="poph-klib-drawer"
            footer={
                <>
                    <SofaButton variant="secondary" disabled={busy} onClick={onClose}>
                        {t("agentKnowledgeTab.uploadClose")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        disabled={busy}
                        onClick={() => {
                            onUploaded(null, null);
                            onClose();
                        }}
                    >
                        {t("agentKnowledgeTab.uploadDone")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-klib-upload">
                <input
                    ref={inputRef}
                    type="file"
                    id="poph-klib-arquivos"
                    className="poph-klib-upload__input"
                    accept={ACCEPT}
                    multiple
                    onChange={(event) => {
                        void receive(event.target.files).then(() => {
                            if (inputRef.current !== null) inputRef.current.value = "";
                        });
                    }}
                />
                <button
                    type="button"
                    className={
                        dragging
                            ? "poph-klib-dropzone poph-klib-dropzone--over"
                            : "poph-klib-dropzone"
                    }
                    onClick={() => inputRef.current?.click()}
                    onDragOver={(event) => {
                        event.preventDefault();
                        setDragging(true);
                    }}
                    onDragLeave={() => setDragging(false)}
                    onDrop={(event) => {
                        event.preventDefault();
                        setDragging(false);
                        void receive(event.dataTransfer.files);
                    }}
                >
                    <IconUpload size={22} aria-hidden="true" className="poph-klib-dropzone__icon" />
                    <span className="poph-klib-dropzone__title">
                        {t("agentKnowledgeTab.uploadDropzone")}
                    </span>
                    <span className="poph-klib-dropzone__hint">
                        {t("agentKnowledgeTab.uploadFormats")}
                    </span>
                    <span className="poph-klib-dropzone__note">
                        {t("agentKnowledgeTab.uploadUnsupportedHint")}
                    </span>
                </button>

                <SofaField
                    label={t("agentKnowledgeTab.uploadDestination")}
                    hint={
                        destination === ""
                            ? t("library.uploadCreateGroupHint")
                            : t("library.siteGroupHint")
                    }
                    htmlFor="poph-klib-upload-grupo"
                >
                    {(control) => (
                        <SofaSelect
                            {...withoutDescribedBy(control)}
                            value={destination}
                            onChange={(event) => changeDestination(event.target.value)}
                        >
                            <option value="">
                                {t("agentKnowledgeTab.uploadCreateGroup")}
                            </option>
                            {groups.map((group) => (
                                <option key={group.id} value={group.id}>
                                    {group.name}
                                </option>
                            ))}
                        </SofaSelect>
                    )}
                </SofaField>

                {agents.length > 0 && (
                    <div className="poph-klib-upload__agents">
                        <p className="poph-klib-upload__label">{t("library.uploadAgents")}</p>
                        <div className="poph-klib-upload__agent-list">
                            {agents.map((agent) => (
                                <SofaCheckbox
                                    key={agent.id}
                                    label={agent.name}
                                    checked={selected.includes(agent.id)}
                                    onChange={() =>
                                        setSelected((current) =>
                                            current.includes(agent.id)
                                                ? current.filter((id) => id !== agent.id)
                                                : [...current, agent.id],
                                        )
                                    }
                                />
                            ))}
                        </div>
                    </div>
                )}

                <p className="poph-klib-upload__label">
                    {t("library.uploadCount", { count: entries.length })}
                </p>

                {entries.length === 0 ? (
                    <p className="poph-klib-upload__empty">
                        {t("agentKnowledgeTab.uploadEmptyList")}
                    </p>
                ) : (
                    <ul className="poph-klib-upload__list">
                        {entries.map((entry) => (
                            <li key={entry.id} className="poph-klib-upload__entry">
                                <div className="poph-klib-upload__row">
                                    <span className="poph-klib-upload__name">
                                        {entry.name} · {sizeLabel(entry.size, formatNumber)}
                                    </span>
                                    <span
                                        className={[
                                            "poph-klib-upload__state",
                                            entry.state === "ready"
                                                ? "poph-klib-upload__state--ready"
                                                : "",
                                            entry.state === "failed"
                                                ? "poph-klib-upload__state--failed"
                                                : "",
                                        ]
                                            .filter(Boolean)
                                            .join(" ")}
                                    >
                                        {entry.state === "ready"
                                            ? t(
                                                  entry.snippets === 1
                                                      ? "agentKnowledgeTab.uploadReadyOne"
                                                      : "agentKnowledgeTab.uploadReadyMany",
                                                  { count: entry.snippets },
                                              )
                                            : entry.state === "failed"
                                              ? t("library.uploadFailedShort")
                                              : entry.state === "saving"
                                                ? t("agentKnowledgeTab.uploadIndexing")
                                                : entry.state === "reading"
                                                  ? t("agentKnowledgeTab.uploadReading")
                                                  : t("agentKnowledgeTab.uploadPending")}
                                    </span>
                                    {entry.state === "failed" && (
                                        <SofaButton
                                            variant="subtle"
                                            size="sm"
                                            disabled={busy}
                                            onClick={() => retry(entry)}
                                        >
                                            {t("library.retry")}
                                        </SofaButton>
                                    )}
                                </div>
                                {entry.state === "failed" &&
                                    entry.reason !== undefined && (
                                        <p className="poph-klib-upload__reason">
                                            {entry.reason}
                                        </p>
                                    )}
                                <SofaProgress
                                    value={progressOf(entry)}
                                    height={6}
                                    color={
                                        entry.state === "failed"
                                            ? "var(--poph-danger)"
                                            : entry.state === "ready"
                                              ? "var(--poph-success)"
                                              : "var(--poph-accent)"
                                    }
                                />
                            </li>
                        ))}
                    </ul>
                )}

                {ready > 0 && (
                    <SofaBanner
                        tone="success"
                        title={t(
                            ready === 1 ? "library.uploadSuccessOne" : "library.uploadSuccess",
                            { count: ready },
                        )}
                    />
                )}
            </div>
        </SofaDrawer>
    );
}
