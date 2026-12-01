import { useEffect, useRef, useState } from "react";
import {
    IconUpload,
    SofaBanner,
    SofaButton,
    SofaDrawer,
    SofaField,
    SofaProgress,
    SofaSelect,
    type SofaFieldControlProps,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../../api/client";
import { LIMIT_FILE_BYTES } from "../../../api/files";
import {
    LIMIT_ITEM_CONTENT,
    createGroup,
    createItem,
    linkGroup,
    type KnowledgeGroup,
} from "../../../api/knowledge";
import { useI18n } from "../../../i18n";
import { formatNumber } from "../../../i18n/format";
import {
    fileBaseName,
    sizeLabel,
    snippetTitle,
    splitText,
} from "./format";

type EntryState = "pending" | "reading" | "saving" | "ready" | "failed";

type Entry = {
    id: string;
    name: string;
    size: number;
    state: EntryState;
    snippets: number;
    reason?: string;
};

export type UploadDrawerProps = {
    orgId: string;
    agentId: string;
    open: boolean;
    groups: KnowledgeGroup[];
    onClose: () => void;
    onUploaded: (groupId: string | null) => void;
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

function progressOf(state: EntryState): number {
    if (state === "ready") return 100;
    if (state === "failed") return 100;
    if (state === "saving") return 65;
    if (state === "reading") return 25;
    return 0;
}

export function UploadDrawer({
    orgId,
    agentId,
    open,
    groups,
    onClose,
    onUploaded,
}: UploadDrawerProps) {
    const { translate: t } = useI18n();
    const inputRef = useRef<HTMLInputElement | null>(null);
    const [entries, setEntries] = useState<Entry[]>([]);
    const [destination, setDestination] = useState("");
    const [dragging, setDragging] = useState(false);
    const [busy, setBusy] = useState(false);

    useEffect(() => {
        if (!open) return;
        setEntries([]);
        setDestination("");
        setDragging(false);
        setBusy(false);
    }, [open]);

    const patch = (id: string, change: Partial<Entry>) => {
        setEntries((current) =>
            current.map((entry) => (entry.id === id ? { ...entry, ...change } : entry)),
        );
    };

    async function storeFile(file: File, entryId: string): Promise<string | null> {
        const lower = file.name.toLocaleLowerCase();
        if (file.size === 0) {
            patch(entryId, { state: "failed", reason: t("agentKnowledgeTab.uploadEmpty") });
            return null;
        }
        if (file.size > LIMIT_FILE_BYTES) {
            patch(entryId, { state: "failed", reason: t("agentKnowledgeTab.uploadTooLarge") });
            return null;
        }
        if (!SUPPORTED.some((extension) => lower.endsWith(extension))) {
            patch(entryId, {
                state: "failed",
                reason: t("agentKnowledgeTab.uploadUnsupported"),
            });
            return null;
        }

        patch(entryId, { state: "reading" });
        let text: string;
        try {
            text = await file.text();
        } catch (failure) {
            patch(entryId, { state: "failed", reason: readableReason(failure) });
            return null;
        }

        const chunks = splitText(text, LIMIT_ITEM_CONTENT);
        if (chunks.length === 0) {
            patch(entryId, { state: "failed", reason: t("agentKnowledgeTab.uploadNoText") });
            return null;
        }

        let groupId = destination;
        if (groupId === "") {
            try {
                const created = await createGroup(orgId, {
                    name: fileBaseName(file.name).slice(0, 120),
                    description: "",
                });
                groupId = created.id;
                await linkGroup(orgId, agentId, created.id);
            } catch (failure) {
                patch(entryId, {
                    state: "failed",
                    reason: t("agentKnowledgeTab.uploadGroupError", {
                        message: readableReason(failure),
                    }),
                });
                return null;
            }
        }

        patch(entryId, { state: "saving" });
        try {
            for (const [index, chunk] of chunks.entries()) {
                await createItem(orgId, groupId, {
                    title: snippetTitle(
                        chunk,
                        fileBaseName(file.name),
                        index + 1,
                        t,
                    ).slice(0, 200),
                    content: chunk,
                });
            }
            patch(entryId, { state: "ready", snippets: chunks.length });
            return groupId;
        } catch (failure) {
            patch(entryId, {
                state: "failed",
                reason: t("agentKnowledgeTab.uploadIndexError", {
                    message: readableReason(failure),
                }),
            });
            return null;
        }
    }

    async function receive(list: FileList | null) {
        if (list === null || list.length === 0) return;
        const files = [...list];
        const added: Entry[] = files.map((file, index) => ({
            id: `${Date.now()}-${index}-${file.name}`,
            name: file.name,
            size: file.size,
            state: "pending",
            snippets: 0,
        }));
        setEntries((current) => [...current, ...added]);
        setBusy(true);
        let lastGroup: string | null = null;
        for (const [index, file] of files.entries()) {
            const entry = added[index];
            if (entry === undefined) continue;
            const groupId = await storeFile(file, entry.id);
            if (groupId !== null) lastGroup = groupId;
        }
        setBusy(false);
        if (lastGroup !== null) onUploaded(lastGroup);
    }

    const ready = entries.filter((entry) => entry.state === "ready").length;

    return (
        <SofaDrawer
            open={open}
            onOpenChange={(next) => {
                if (!next && !busy) onClose();
            }}
            title={t("agentKnowledgeTab.uploadTitle")}
            description={t("agentKnowledgeTab.uploadDescription")}
            closeLabel={t("agentKnowledgeTab.uploadClose")}
            size="lg"
            className="poph-knw__drawer"
            footer={
                <>
                    <SofaButton variant="subtle" disabled={busy} onClick={onClose}>
                        {t("agentKnowledgeTab.uploadClose")}
                    </SofaButton>
                    <SofaButton
                        variant="primary"
                        disabled={busy}
                        onClick={() => {
                            onUploaded(null);
                            onClose();
                        }}
                    >
                        {t("agentKnowledgeTab.uploadDone")}
                    </SofaButton>
                </>
            }
        >
            <div className="poph-knw__upload">
                <input
                    ref={inputRef}
                    type="file"
                    id="poph-conhecimento-arquivos"
                    className="poph-knw__file-input"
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
                            ? "poph-knw__dropzone poph-knw__dropzone--over"
                            : "poph-knw__dropzone"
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
                    <IconUpload size={22} aria-hidden="true" className="poph-knw__upload-icon" />
                    <span className="poph-knw__dropzone-title">
                        {t("agentKnowledgeTab.uploadDropzone")}
                    </span>
                    <span className="poph-knw__dropzone-hint">
                        {t("agentKnowledgeTab.uploadFormats")}
                    </span>
                    <span className="poph-knw__dropzone-note">
                        {t("agentKnowledgeTab.uploadUnsupportedHint")}
                    </span>
                </button>

                <SofaField
                    label={t("agentKnowledgeTab.uploadDestination")}
                    htmlFor="poph-conhecimento-grupo"
                >
                    {(control) => (
                        <SofaSelect
                            {...withoutDescribedBy(control)}
                            value={destination}
                            onChange={(event) => setDestination(event.target.value)}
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

                <p className="poph-knw__upload-label">
                    {t("agentKnowledgeTab.uploadSent")}
                </p>

                {entries.length === 0 ? (
                    <p className="poph-knw__upload-empty">
                        {t("agentKnowledgeTab.uploadEmptyList")}
                    </p>
                ) : (
                    <ul className="poph-knw__upload-list">
                        {entries.map((entry) => (
                            <li key={entry.id} className="poph-knw__upload-entry">
                                <div className="poph-knw__upload-row">
                                    <span className="poph-knw__upload-name">
                                        {entry.name} · {sizeLabel(entry.size, formatNumber)}
                                    </span>
                                    <span
                                        className={[
                                            "poph-knw__upload-state",
                                            entry.state === "ready"
                                                ? "poph-knw__upload-state--ready"
                                                : "",
                                            entry.state === "failed"
                                                ? "poph-knw__upload-state--failed"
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
                                              ? t("agentKnowledgeTab.uploadFailed", {
                                                    reason: entry.reason ?? "",
                                                })
                                              : entry.state === "saving"
                                                ? t("agentKnowledgeTab.uploadIndexing")
                                                : entry.state === "reading"
                                                  ? t("agentKnowledgeTab.uploadReading")
                                                  : t("agentKnowledgeTab.uploadPending")}
                                    </span>
                                </div>
                                <SofaProgress
                                    value={progressOf(entry.state)}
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
                    <SofaBanner tone="success" title={t("agentKnowledgeTab.uploadSuccess")} />
                )}
            </div>
        </SofaDrawer>
    );
}
