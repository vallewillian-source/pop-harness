import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import {
    IconMessage,
    IconPlus,
    SofaBanner,
    SofaButton,
    SofaEmptyState,
    SofaErrorState,
    SofaSkeleton,
} from "@sofacoding/sofa-ui";
import { ApiError } from "../../api/client";
import {
    LATE_MESSAGE_POLL_INTERVAL_MS,
    LATE_MESSAGE_POLL_MAX_ATTEMPTS,
    LIMIT_FILE_BYTES,
    createTestConversation,
    getTestHistory,
    listTestConversations,
    reopenTestConversation,
    sendTestMessage,
    type TestConversation,
    type TestHistory,
    type TestMessage,
    type TestMessageEventData,
    type TestTurn,
    type TurnEvent,
} from "../../api/testChat";
import {
    downloadContent,
    agentFileOrigin,
    clientAttachmentOrigin,
    readAsDataUrl,
    type FileOrigin,
} from "../../api/testFile";
import {
    interleaveTurns,
    phraseForStateWithoutResponse,
    readTurnRetrieved,
    readTurnTimings,
    turnDuration,
} from "../../api/turnWhy";
import { useI18n } from "../../i18n";
import { useAgentWorkspace } from "../../components/agents/agentData";
import { ConversationList } from "../../components/agents/test/ConversationList";
import { ChatHeader } from "../../components/agents/test/ChatHeader";
import {
    AgentBubble,
    ClientBubble,
    NoResponseBubble,
    StreamingAgentBubble,
    type BubbleFile,
} from "../../components/agents/test/MessageBubble";
import { Composer } from "../../components/agents/test/Composer";
import { WhyDrawer } from "../../components/agents/test/WhyDrawer";
import {
    conversationStamp,
    lastMessageText,
    readableSize,
    turnFiles,
} from "../../components/agents/test/helpers";
import { PreviewFileTest, type PreviewImage } from "../../components/PreviewFileTest";
import { SuggestedQuestions } from "../../components/setup/SuggestedQuestions";
import {
    parseExampleQuestions,
    readExampleQuestions,
    saveExampleQuestions,
    type ExampleQuestions,
} from "../../components/setup/exampleQuestions";
import "../../styles/agent-test.css";

const ACCEPTED = ".jpg,.jpeg,.png,.gif,.webp,.pdf,.doc,.docx,.xls,.xlsx,.ppt,.pptx";

type Notice = {
    tone: "info" | "success" | "warn" | "danger";
    title: string;
    text: string;
} | null;

type StreamingTurn = {
    at: number;
    textClient: string;
    filesClient: string[];
    response: string;
    tools: string[];
    sources: number | null;
    transferred: boolean;
    error: string | null;
};

function fields(event: TurnEvent): Record<string, unknown> {
    return event.data && typeof event.data === "object"
        ? (event.data as Record<string, unknown>)
        : {};
}

function text(value: unknown): string | null {
    return typeof value === "string" && value !== "" ? value : null;
}

function aborted(failure: unknown): boolean {
    return (
        (failure instanceof DOMException || failure instanceof Error) &&
        failure.name === "AbortError"
    );
}

function wait(milliseconds: number): Promise<void> {
    return new Promise((resolve) => {
        setTimeout(resolve, milliseconds);
    });
}

function messageSignature(read: TestHistory): Set<string> {
    const signature = new Set<string>();
    for (const message of read.messages) {
        signature.add(`message:${message.id}`);
        for (const attachment of message.attachments) {
            signature.add(`attachment:${attachment.id}`);
        }
    }
    return signature;
}

function hasUnseenContent(baseline: Set<string>, read: TestHistory): boolean {
    return read.messages.some(
        (message) =>
            !baseline.has(`message:${message.id}`) ||
            message.attachments.some((attachment) => !baseline.has(`attachment:${attachment.id}`)),
    );
}

function hasUnseenAttachment(baseline: Set<string>, read: TestHistory): boolean {
    return read.messages.some((message) =>
        message.attachments.some((attachment) => !baseline.has(`attachment:${attachment.id}`)),
    );
}

export function AgentTestTab() {
    const { orgId, agentId } = useAgentWorkspace();
    const { translate, locale } = useI18n();
    const navigate = useNavigate();
    const location = useLocation();
    const [suggested] = useState<ExampleQuestions | null>(() => {
        const routeState = location.state as { exampleQuestions?: unknown } | null;
        const fromRoute = parseExampleQuestions(routeState?.exampleQuestions);
        if (fromRoute !== null) {
            saveExampleQuestions(orgId, agentId, fromRoute);
            return fromRoute;
        }
        return readExampleQuestions(orgId, agentId);
    });

    const [conversations, setConversations] = useState<TestConversation[]>([]);
    const [nextCursor, setNextCursor] = useState<string | null>(null);
    const [listLoading, setListLoading] = useState(true);
    const [listError, setListError] = useState<string | null>(null);
    const [creating, setCreating] = useState(false);

    const [activeId, setActiveId] = useState<string | null>(null);
    const [history, setHistory] = useState<TestHistory | null>(null);
    const [historyLoading, setHistoryLoading] = useState(false);
    const [historyError, setHistoryError] = useState<string | null>(null);

    const [draft, setDraft] = useState("");
    const [files, setFiles] = useState<File[]>([]);
    const [draftError, setDraftError] = useState<string | null>(null);
    const [fileError, setFileError] = useState<string | null>(null);
    const [sending, setSending] = useState(false);
    const [turn, setTurn] = useState<StreamingTurn | null>(null);
    const [cancelled, setCancelled] = useState(false);
    const [notice, setNotice] = useState<Notice>(null);
    const [reopenedNotice, setReopenedNotice] = useState(false);
    const [reopening, setReopening] = useState(false);

    const [whyId, setWhyId] = useState<string | null>(null);
    const [preview, setPreview] = useState<PreviewImage | null>(null);
    const [downloading, setDownloading] = useState<string | null>(null);
    const [downloadError, setDownloadError] = useState<string | null>(null);

    const activeRef = useRef<string | null>(null);
    const controlRef = useRef<AbortController | null>(null);
    const latePollRef = useRef(0);
    const logRef = useRef<HTMLDivElement | null>(null);
    const previewOrder = useRef(0);
    const downloadUrls = useRef<Set<string>>(new Set());

    const failureText = (failure: unknown): string =>
        failure instanceof Error ? failure.message : translate("testChat.fallbackUnknown");

    const updateList = useCallback(async () => {
        const list = await listTestConversations(orgId, agentId);
        setConversations((current) => {
            const fresh = new Set(list.items.map((item) => item.id));
            return [...list.items, ...current.filter((item) => !fresh.has(item.id))];
        });
        setNextCursor(list.next_cursor);
    }, [orgId, agentId]);

    const applyHistory = useCallback((read: TestHistory) => {
        setHistory(read);
        setConversations((current) =>
            current.map((item) => (item.id === read.conversation.id ? read.conversation : item)),
        );
    }, []);

    const loadHistory = useCallback(
        async (conversationId: string): Promise<TestHistory | null> => {
            setHistoryLoading(true);
            setHistoryError(null);
            try {
                const read = await getTestHistory(orgId, agentId, conversationId);
                if (activeRef.current !== conversationId) return null;
                applyHistory(read);
                return read;
            } catch (error) {
                if (activeRef.current === conversationId) setHistoryError(failureText(error));
                return null;
            } finally {
                if (activeRef.current === conversationId) setHistoryLoading(false);
            }
        },
        [orgId, agentId, translate, applyHistory],
    );

    const pollLateMessages = useCallback(
        async (conversationId: string, baseline: Set<string>) => {
            const generation = latePollRef.current + 1;
            latePollRef.current = generation;
            let seen = baseline;
            for (let attempt = 0; attempt < LATE_MESSAGE_POLL_MAX_ATTEMPTS; attempt += 1) {
                await wait(LATE_MESSAGE_POLL_INTERVAL_MS);
                if (latePollRef.current !== generation || activeRef.current !== conversationId) {
                    return;
                }
                let fresh: TestHistory;
                try {
                    fresh = await getTestHistory(orgId, agentId, conversationId);
                } catch {
                    continue;
                }
                if (latePollRef.current !== generation || activeRef.current !== conversationId) {
                    return;
                }
                if (!hasUnseenContent(seen, fresh)) continue;
                const delivered = hasUnseenAttachment(seen, fresh);
                seen = messageSignature(fresh);
                applyHistory(fresh);
                void updateList().catch(() => undefined);
                if (delivered) return;
            }
        },
        [orgId, agentId, applyHistory, updateList],
    );

    const releaseUrls = useCallback(() => {
        for (const url of [...downloadUrls.current]) URL.revokeObjectURL(url);
        downloadUrls.current.clear();
    }, []);

    const openConversation = useCallback(
        (conversationId: string) => {
            latePollRef.current += 1;
            controlRef.current?.abort();
            controlRef.current = null;
            activeRef.current = conversationId;
            setActiveId(conversationId);
            setHistory(null);
            setHistoryError(null);
            setTurn(null);
            setNotice(null);
            setReopenedNotice(false);
            setSending(false);
            setDraft("");
            setFiles([]);
            setDraftError(null);
            setFileError(null);
            setCancelled(false);
            setWhyId(null);
            previewOrder.current += 1;
            setPreview(null);
            setDownloading(null);
            setDownloadError(null);
            releaseUrls();
            void loadHistory(conversationId);
        },
        [loadHistory, releaseUrls],
    );

    useEffect(() => {
        let cancelledList = false;
        setListLoading(true);
        setListError(null);
        listTestConversations(orgId, agentId)
            .then((list) => {
                if (cancelledList) return;
                setConversations(list.items);
                setNextCursor(list.next_cursor);
                const first = list.items[0];
                if (first) openConversation(first.id);
            })
            .catch((error: unknown) => {
                if (!cancelledList) setListError(failureText(error));
            })
            .finally(() => {
                if (!cancelledList) setListLoading(false);
            });
        return () => {
            cancelledList = true;
            controlRef.current?.abort();
        };
    }, [orgId, agentId, openConversation]);

    useEffect(
        () => () => {
            latePollRef.current += 1;
            releaseUrls();
        },
        [releaseUrls],
    );

    useEffect(() => {
        const log = logRef.current;
        if (log) log.scrollTop = log.scrollHeight;
    }, [history, turn]);

    const reloadList = useCallback(() => {
        setListError(null);
        setListLoading(true);
        updateList()
            .catch((error: unknown) => setListError(failureText(error)))
            .finally(() => setListLoading(false));
    }, [updateList, translate]);

    const loadMore = async () => {
        if (nextCursor === null) return;
        try {
            const list = await listTestConversations(orgId, agentId, nextCursor);
            setConversations((current) => [...current, ...list.items]);
            setNextCursor(list.next_cursor);
        } catch (error) {
            setListError(failureText(error));
        }
    };

    const createConversation = async () => {
        setCreating(true);
        setNotice(null);
        try {
            const fresh = await createTestConversation(orgId, agentId);
            setConversations((current) => [fresh, ...current]);
            openConversation(fresh.id);
        } catch (error) {
            setNotice({
                tone: "danger",
                title: translate("agentTestTab.newConversationError"),
                text: failureText(error),
            });
        } finally {
            setCreating(false);
        }
    };

    const handleEvent = (event: TurnEvent) => {
        const data = fields(event);
        switch (event.kind) {
            case "mensagem": {
                const payload = data as TestMessageEventData;
                if (payload.reopened === true) setReopenedNotice(true);
                break;
            }
            case "texto": {
                const delta = text(data.delta) ?? "";
                setTurn((current) =>
                    current === null ? current : { ...current, response: current.response + delta },
                );
                break;
            }
            case "base": {
                const sources = Array.isArray(data.sources) ? data.sources.length : 0;
                setTurn((current) => (current === null ? current : { ...current, sources }));
                break;
            }
            case "ferramenta": {
                const name = text(data.name) ?? translate("agentTestTab.toolFallback");
                setTurn((current) =>
                    current === null ? current : { ...current, tools: [...current.tools, name] },
                );
                break;
            }
            case "transferencia":
                setTurn((current) => (current === null ? current : { ...current, transferred: true }));
                break;
            case "fim": {
                const state = text(data.state) ?? "desconhecido";
                const final = text(data.text);
                if (final !== null) {
                    setTurn((current) => (current === null ? current : { ...current, response: final }));
                }
                if (state === "failed") {
                    setNotice({
                        tone: "danger",
                        title: translate("testChat.turnFailedTitle"),
                        text: text(data.error) ?? translate("testChat.turnFailedText"),
                    });
                } else if (state === "skipped") {
                    setNotice({
                        tone: "info",
                        title: translate("testChat.skippedTitle"),
                        text: translate("testChat.skippedText"),
                    });
                }
                break;
            }
            case "erro":
                setTurn((current) =>
                    current === null
                        ? current
                        : {
                              ...current,
                              error: text(data.message) ?? translate("testChat.turnStartError"),
                          },
                );
                break;
            default:
                break;
        }
    };

    const noticeFor = (failure: unknown): Notice => {
        if (failure instanceof ApiError) {
            if (failure.status === 409) {
                return {
                    tone: "warn",
                    title: translate("testChat.busyTitle"),
                    text: translate("testChat.busyText"),
                };
            }
            if (failure.status === 503) {
                return {
                    tone: "danger",
                    title: translate("testChat.noTurnTitle"),
                    text: translate("testChat.noTurnText"),
                };
            }
        }
        return {
            tone: "danger",
            title: translate("agentTestTab.turnErrorTitle"),
            text: failureText(failure),
        };
    };

    const sendMessage = async (conversationId: string, typed: string, sent: File[]) => {
        latePollRef.current += 1;
        setDraftError(null);
        setFileError(null);
        setNotice(null);
        setReopenedNotice(false);
        setCancelled(false);
        setDraft("");
        setFiles([]);

        const control = new AbortController();
        controlRef.current = control;
        setSending(true);
        setTurn({
            at: Date.now(),
            textClient: typed,
            filesClient: sent.map((file) => file.name),
            response: "",
            tools: [],
            sources: null,
            transferred: false,
            error: null,
        });

        let started = false;
        try {
            await sendTestMessage(
                orgId,
                agentId,
                conversationId,
                { text: typed, files: sent },
                {
                    signal: control.signal,
                    onEvent: (event) => {
                        if (activeRef.current !== conversationId) return;
                        started = true;
                        handleEvent(event);
                    },
                },
            );
        } catch (failure) {
            if (activeRef.current === conversationId) {
                if (aborted(failure)) {
                    setCancelled(true);
                    setNotice({
                        tone: "info",
                        title: translate("testChat.cancelTitle"),
                        text: translate("testChat.cancelText"),
                    });
                } else {
                    setNotice(noticeFor(failure));
                    if (!started) {
                        setDraft(typed);
                        setFiles(sent);
                    }
                }
            }
        } finally {
            if (activeRef.current === conversationId) {
                const read = await loadHistory(conversationId);
                void updateList().catch(() => undefined);
                if (read !== null && activeRef.current === conversationId) {
                    void pollLateMessages(conversationId, messageSignature(read));
                }
            }
            if (controlRef.current === control) {
                controlRef.current = null;
                setSending(false);
                setTurn(null);
            }
        }
    };

    const send = async () => {
        if (sending || history === null) return;
        const typed = draft.trim();
        if (typed === "" && files.length === 0) {
            setDraftError(translate("testChat.invalidMessage"));
            return;
        }
        await sendMessage(history.conversation.id, typed, files);
    };

    const askSuggested = async (question: string) => {
        if (sending || creating || history?.conversation.status === "transferred") return;
        let conversationId = history?.conversation.id ?? null;
        if (conversationId === null) {
            setCreating(true);
            setDraftError(null);
            setNotice(null);
            try {
                const fresh = await createTestConversation(orgId, agentId);
                conversationId = fresh.id;
                activeRef.current = fresh.id;
                setActiveId(fresh.id);
                setConversations((current) => [
                    fresh,
                    ...current.filter((item) => item.id !== fresh.id),
                ]);
                setHistory({ conversation: fresh, messages: [], turns: [] });
                setHistoryError(null);
                setWhyId(null);
            } catch (error) {
                setNotice({
                    tone: "danger",
                    title: translate("agentTestTab.newConversationError"),
                    text: failureText(error),
                });
                return;
            } finally {
                setCreating(false);
            }
        }
        await sendMessage(conversationId, question.trim(), []);
    };

    const cancelTurn = () => {
        controlRef.current?.abort();
    };

    const chooseFiles = (chosen: File[]) => {
        const accepted: File[] = [];
        let rejected: string | null = null;
        for (const file of chosen) {
            if (file.size > LIMIT_FILE_BYTES) {
                rejected = translate("testChat.fileTooLarge", {
                    name: file.name,
                    size: readableSize(file.size),
                });
                continue;
            }
            accepted.push(file);
        }
        setFileError(rejected);
        if (accepted.length > 0) setFiles((current) => [...current, ...accepted]);
    };

    const reopen = async () => {
        if (history === null || reopening || sending) return;
        const conversationId = history.conversation.id;
        setReopening(true);
        setNotice(null);
        try {
            await reopenTestConversation(
                orgId,
                agentId,
                conversationId,
                history.conversation.version,
            );
            setNotice({
                tone: "success",
                title: translate("testChat.reopenedTitle"),
                text: translate("testChat.reopenedText"),
            });
        } catch (error) {
            if (error instanceof ApiError && error.status === 412) {
                setNotice({
                    tone: "warn",
                    title: translate("testChat.conflictTitle"),
                    text: translate("testChat.conflictText"),
                });
            } else {
                setNotice({
                    tone: "danger",
                    title: translate("testChat.reopenErrorTitle"),
                    text: failureText(error),
                });
            }
        } finally {
            setReopening(false);
            if (activeRef.current === conversationId) {
                await loadHistory(conversationId);
                void updateList().catch(() => undefined);
            }
        }
    };

    const download = async (origin: FileOrigin) => {
        setDownloading(origin.key);
        setDownloadError(null);
        try {
            const file = await downloadContent(origin.path);
            const url = URL.createObjectURL(file.blob);
            downloadUrls.current.add(url);
            const link = document.createElement("a");
            link.href = url;
            link.download = file.name ?? origin.name;
            document.body.appendChild(link);
            link.click();
            link.remove();
        } catch (error) {
            setDownloadError(failureText(error));
        } finally {
            setDownloading(null);
        }
    };

    const view = async (origin: FileOrigin) => {
        const order = previewOrder.current + 1;
        previewOrder.current = order;
        setPreview({ origin, state: "carregando", src: null, error: null });
        try {
            const file = await downloadContent(origin.path);
            const src = await readAsDataUrl(file.blob, origin.mime);
            if (order !== previewOrder.current) return;
            setPreview({ origin, state: "pronta", src, error: null });
        } catch (error) {
            if (order !== previewOrder.current) return;
            setPreview({ origin, state: "erro", src: null, error: failureText(error) });
        }
    };

    const fileActions = {
        downloading,
        onView: (origin: FileOrigin) => void view(origin),
        onDownload: (origin: FileOrigin) => void download(origin),
    };

    const turns = history?.turns ?? [];
    const messages = history?.messages ?? [];
    const turnsById = useMemo(() => new Map(turns.map((item) => [item.id, item])), [turns]);
    const numberTurn = useMemo(
        () => new Map(turns.map((item, index): [string, number] => [item.id, index + 1])),
        [turns],
    );
    const noResponse = useMemo(
        () => turns.filter((item) => !messages.some((message) => message.turn_id === item.id)),
        [turns, messages],
    );
    const record = useMemo(() => interleaveTurns(messages, noResponse), [messages, noResponse]);
    const transferred = history?.conversation.status === "transferred";

    const previews = useMemo<Record<string, string | null>>(() => {
        if (history === null) return {};
        return { [history.conversation.id]: lastMessageText(history.messages) };
    }, [history]);

    const filesOf = (message: TestMessage): BubbleFile[] => {
        if (history === null) return [];
        return message.attachments.map((attachment) => ({
            key: attachment.id,
            name: attachment.name,
            sizeBytes: attachment.size_bytes,
            origin: clientAttachmentOrigin(
                orgId,
                agentId,
                history.conversation.id,
                message.id,
                attachment,
            ),
        }));
    };

    const agentFiles = (item: TestTurn | undefined): BubbleFile[] => {
        if (item === undefined) return [];
        return turnFiles(item).map((file) => ({
            key: file.id,
            name: file.name,
            sizeBytes: file.size_bytes,
            origin: agentFileOrigin(orgId, agentId, file),
        }));
    };

    const outboundFiles = (message: TestMessage): BubbleFile[] => {
        const turn = message.turn_id ? turnsById.get(message.turn_id) : undefined;
        const sent = agentFiles(turn);
        const seenHashes = new Set(turnFiles(turn).map((file) => file.sha256));
        const shaByKey = new Map(
            message.attachments.map((attachment) => [
                `attachment:${attachment.id}`,
                attachment.sha256,
            ]),
        );
        const attached = filesOf(message).filter((file) => {
            const sha256 = shaByKey.get(file.key) ?? "";
            if (sha256 !== "" && seenHashes.has(sha256)) return false;
            if (sha256 !== "") seenHashes.add(sha256);
            return true;
        });
        return [...sent, ...attached];
    };

    const indicators = (item: TestTurn | undefined) => {
        if (item === undefined) return null;
        const retrieved = readTurnRetrieved(item.retrieved);
        const duration = turnDuration(item.started_at, item.finished_at, readTurnTimings(item.timings));
        return {
            sources: retrieved.excerpts.length,
            products: retrieved.products.length,
            latencyMs: duration,
            onWhy: () => {
                setWhyId(item.id);
                if (activeRef.current !== null) void loadHistory(activeRef.current);
            },
        };
    };

    const chatting = history !== null;
    const title =
        history === null
            ? translate("agentTestTab.newConversation")
            : translate("agentTestTab.conversationTitle", {
                  date: conversationStamp(history.conversation.created_at, locale),
              });
    const whyTurn = whyId === null ? null : (turnsById.get(whyId) ?? null);
    const busy = historyLoading && history === null;

    return (
        <div className="poph-tst">
            <ConversationList
                conversations={conversations}
                activeId={activeId}
                previews={previews}
                loading={listLoading}
                error={listError}
                creating={creating}
                nextCursor={nextCursor}
                onSelect={openConversation}
                onCreate={() => void createConversation()}
                onRetry={reloadList}
                onLoadMore={() => void loadMore()}
            />

            <section className="poph-tst__chat" aria-label={title}>
                {activeId === null ? (
                    <div className="poph-tst__choose">
                        <SofaEmptyState
                            icon={<IconMessage size={20} aria-hidden="true" />}
                            title={translate("agentTestTab.chooseTitle")}
                            description={translate("agentTestTab.chooseDescription")}
                            action={
                                <SofaButton
                                    variant="primary"
                                    icon={<IconPlus size={14} aria-hidden="true" />}
                                    loading={creating}
                                    onClick={() => void createConversation()}
                                >
                                    {translate("agentTestTab.newConversation")}
                                </SofaButton>
                            }
                        />
                        {suggested !== null && (
                            <SuggestedQuestions
                                value={suggested}
                                onPick={(question) => void askSuggested(question)}
                                busy={sending || creating || listLoading}
                            />
                        )}
                    </div>
                ) : historyError !== null && history === null ? (
                    <div className="poph-tst__choose">
                        <SofaErrorState
                            title={translate("testChat.openErrorTitle")}
                            description={translate("testChat.openErrorDescription")}
                            details={historyError}
                            retry={{
                                label: translate("testChat.retry"),
                                onClick: () => {
                                    if (activeId !== null) void loadHistory(activeId);
                                },
                            }}
                        />
                    </div>
                ) : busy || history === null ? (
                    <div className="poph-tst__choose" aria-busy="true">
                        <SofaSkeleton lines={6} />
                    </div>
                ) : (
                    <>
                        <ChatHeader title={title} />

                        {transferred && (
                            <div className="poph-tst__transferred">
                                <SofaBanner
                                    tone="warn"
                                    title={translate("testChat.transferredTitle")}
                                >
                                    {translate("testChat.transferredDescription")}
                                </SofaBanner>
                                <SofaButton
                                    variant="secondary"
                                    size="sm"
                                    loading={reopening}
                                    disabled={sending}
                                    onClick={() => void reopen()}
                                >
                                    {translate("agentTestTab.reopen")}
                                </SofaButton>
                            </div>
                        )}

                        {reopenedNotice && (
                            <div className="poph-tst__reopened">
                                <SofaBanner tone="info">
                                    {translate("testChat.reopenedNotice")}
                                </SofaBanner>
                            </div>
                        )}

                        <div
                            ref={logRef}
                            className="poph-tst__messages"
                            role="log"
                            aria-live="polite"
                            aria-label={translate("testChat.logLabel")}
                        >
                            {record.length === 0 && turn === null && (
                                <p className="poph-tst__empty">{translate("testChat.noMessages")}</p>
                            )}

                            {record.map((item) =>
                                item.kind === "message" ? (
                                    item.message.direction === "in" ? (
                                        <ClientBubble
                                            key={item.message.id}
                                            text={item.message.text}
                                            at={item.message.created_at}
                                            files={filesOf(item.message)}
                                            actions={fileActions}
                                        />
                                    ) : (
                                        <AgentBubble
                                            key={item.message.id}
                                            text={item.message.text}
                                            files={outboundFiles(item.message)}
                                            actions={fileActions}
                                            indicators={indicators(
                                                item.message.turn_id
                                                    ? turnsById.get(item.message.turn_id)
                                                    : undefined,
                                            )}
                                        />
                                    )
                                ) : (
                                    <NoResponseBubble
                                        key={`turno-${item.turn.id}`}
                                        text={phraseForStateWithoutResponse(item.turn.state)}
                                        error={item.turn.error}
                                        number={numberTurn.get(item.turn.id) ?? null}
                                        state={item.turn.state}
                                        onWhy={() => {
                                            setWhyId(item.turn.id);
                                            if (activeRef.current !== null) {
                                                void loadHistory(activeRef.current);
                                            }
                                        }}
                                    />
                                ),
                            )}

                            {turn !== null && (
                                <>
                                    <ClientBubble
                                        text={turn.textClient === "" ? null : turn.textClient}
                                        at={turn.at}
                                        files={[]}
                                        actions={fileActions}
                                    />
                                    <StreamingAgentBubble
                                        text={turn.response}
                                        tools={turn.tools}
                                        sources={turn.sources}
                                        error={turn.error}
                                        cancelled={cancelled}
                                    />
                                </>
                            )}

                            {(notice !== null || downloadError !== null) && (
                                <div className="poph-tst__notice">
                                    {notice !== null && (
                                        <SofaBanner tone={notice.tone} title={notice.title}>
                                            {notice.text}
                                        </SofaBanner>
                                    )}
                                    {downloadError !== null && (
                                        <SofaBanner
                                            tone="danger"
                                            title={translate("testChat.sendErrorTitle")}
                                        >
                                            {downloadError}
                                        </SofaBanner>
                                    )}
                                </div>
                            )}
                        </div>

                        {chatting && suggested !== null && (
                            <div className="poph-tst__suggested">
                                <SuggestedQuestions
                                    value={suggested}
                                    onPick={(question) => void askSuggested(question)}
                                    busy={sending || creating || transferred}
                                />
                            </div>
                        )}

                        {chatting && (
                            <Composer
                                value={draft}
                                files={files}
                                sending={sending}
                                disabled={transferred}
                                accept={ACCEPTED}
                                error={draftError}
                                fileError={fileError}
                                onChange={(value) => {
                                    setDraft(value);
                                    setDraftError(null);
                                }}
                                onSend={() => void send()}
                                onCancel={cancelTurn}
                                onFiles={(chosen) => chooseFiles(chosen)}
                                onRemoveFile={(index) =>
                                    setFiles((current) =>
                                        current.filter((_, position) => position !== index),
                                    )
                                }
                            />
                        )}
                    </>
                )}
            </section>

            <WhyDrawer
                open={whyId !== null}
                turn={whyTurn}
                loading={historyLoading}
                error={whyId !== null ? historyError : null}
                onClose={() => setWhyId(null)}
                onRetry={() => {
                    if (activeRef.current !== null) void loadHistory(activeRef.current);
                }}
                onEditInstructions={() => {
                    setWhyId(null);
                    navigate(
                        `/orgs/${encodeURIComponent(orgId)}/agents/${encodeURIComponent(agentId)}/instructions`,
                    );
                }}
            />

            <PreviewFileTest
                preview={preview}
                onClose={() => {
                    previewOrder.current += 1;
                    setPreview(null);
                }}
                onTryNew={() => {
                    if (preview !== null) void view(preview.origin);
                }}
            />

            <span className="poph-tst__sr" role="status" aria-live="polite">
                {notice === null ? "" : notice.title}
            </span>
        </div>
    );
}
