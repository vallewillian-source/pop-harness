import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { lastThreadByOrg } from "./threadMemory";
import { ApiError } from "../../api/client";
import {
    approveTray,
    cancelTurn,
    createThread,
    createTrayItem,
    isReauthRequired,
    listThreads,
    listTray,
    newClientMessageId,
    sendMessage,
    sendUiResults,
    type AssistantResource,
    type AssistantStreamEvent,
    type AssistantThread as AssistantThreadRecord,
    type AssistantTrayItem,
} from "../../api/assistant";
import {
    ActionExecutor,
    AffordanceProvider,
    PauseController,
    AffordanceRegistry,
    readAffordanceFor,
    snapshotFor,
    useAffordanceRegistry,
    useAssistantPaused,
    type ExecutorAction,
    type ExecutorResult,
} from "../../assistant";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { reauthenticateHuman, reauthAuthTime } from "../../session/human";
import { AssistantChips } from "./AssistantChips";
import { AssistantComposer } from "./AssistantComposer";
import { AssistantHeader } from "./AssistantHeader";
import { AssistantHistory } from "./AssistantHistory";
import { AssistantThread } from "./AssistantThread";
import { AssistantTray } from "./AssistantTray";
import { mascotLabelFor, useAssistantMascot } from "./mascotSignals";
import type { AssistantActivityStep, AssistantChatMessage } from "./AssistantMessage";
import "../../styles/assistant-panel.css";

const ROUTE_BY_PREFIX: ReadonlyArray<{ prefix: string; route: string }> = [
    { prefix: "inbox", route: "inbox" },
    { prefix: "agents", route: "agents" },
    { prefix: "knowledge", route: "knowledge" },
    { prefix: "channels", route: "channels" },
    { prefix: "products", route: "products" },
    { prefix: "departamentos", route: "team" },
    { prefix: "usuarios", route: "team" },
    { prefix: "equipe", route: "team" },
    { prefix: "empresa", route: "company" },
    { prefix: "ajuda", route: "help" },
    { prefix: "flows", route: "flows" },
    { prefix: "operacao", route: "operation" },
];

export function routeIdForPath(pathname: string): string {
    const parts = pathname.split("/").filter(Boolean);
    if (parts[0] !== "orgs") return "home";
    const section = parts[2] ?? "";
    if (section === "inbox") {
        if (parts[3] !== undefined && parts[3] !== "") return "inbox.conversation";
        return "inbox.list";
    }
    if (section === "agents") {
        if (parts[3] === undefined || parts[3] === "") return "agents.list";
        return "agents.instructions";
    }
    const match = ROUTE_BY_PREFIX.find((entry) => entry.prefix === section);
    return match?.route ?? "home";
}

export function scopeForPath(pathname: string): string | undefined {
    const parts = pathname.split("/").filter(Boolean);
    if (parts[0] !== "orgs") return undefined;
    if (parts[2] === "inbox" && parts[3] !== undefined) return `conversation:${parts[3]}`;
    if (parts[2] === "agents" && parts[3] !== undefined) return `agent:${parts[3]}`;
    return undefined;
}

export type AssistantPanelProps = {
    orgId: string;
    routeId?: string;
    scope?: string;
    variant?: "shell" | "inbox";
    registry?: AffordanceRegistry;
    pause?: PauseController;
    onClose?: () => void;
    onNavigate?: (route: string) => void;
    pendingPrompt?: { readonly id: string; readonly text: string } | null;
    onPromptConsumed?: (id: string) => void;
};

type ReauthState = {
    open: boolean;
    ids: string[];
    error: string | null;
    busy: boolean;
};

const EMPTY_REAUTH: ReauthState = { open: false, ids: [], error: null, busy: false };

function describeStep(action: ExecutorAction, t: ReturnType<typeof useI18n>["translate"]): AssistantActivityStep {
    switch (action.type) {
        case "focus":
            return { type: action.type, label: t("assistant.stepFocus", { id: action.id }) };
        case "fill":
            return { type: action.type, label: t("assistant.stepFill", { id: action.id }) };
        case "select":
            return { type: action.type, label: t("assistant.stepSelect", { id: action.id }) };
        case "toggle":
            return { type: action.type, label: t("assistant.stepToggle", { id: action.id }) };
        case "click":
            return { type: action.type, label: t("assistant.stepClick", { id: action.id }) };
        case "navigate":
            return { type: action.type, label: t("assistant.stepNavigate", { route: action.route }) };
        case "scroll":
            return { type: action.type, label: t("assistant.stepScroll", { direction: action.direction }) };
        case "highlight":
            return { type: action.type, label: t("assistant.stepHighlight", { id: action.id }) };
        case "wait_for":
            return { type: action.type, label: t("assistant.stepWaitFor", { screen: action.screen }) };
    }
}

type ReadAction = { type: "read"; id?: string; screen?: boolean };

function readActionOf(action: ExecutorAction): ReadAction | undefined {
    return (action as { type?: string }).type === "read"
        ? (action as unknown as ReadAction)
        : undefined;
}

function AssistantPanelView({
    orgId,
    routeId = "home",
    scope,
    variant = "shell",
    onClose,
    onNavigate,
    pendingPrompt,
    onPromptConsumed,
}: AssistantPanelProps) {
    const { session, level: sessionLevel } = useSession();
    const { translate: t } = useI18n();
    const registry = useAffordanceRegistry();
    const pause = useAssistantPaused();

    const rawLevel = session?.level ?? sessionLevel;
    const level: "read" | "write" | "admin" =
        rawLevel === "write" || rawLevel === "admin"
            ? rawLevel
            : rawLevel === "platform"
              ? "admin"
              : "read";
    const defaultEmail = session?.user?.email ?? "";

    const [threads, setThreads] = useState<AssistantThreadRecord[]>([]);
    const [activeId, setActiveId] = useState<string | null>(null);
    const [messages, setMessages] = useState<Record<string, AssistantChatMessage[]>>({});
    const [tray, setTray] = useState<AssistantTrayItem[]>([]);
    const [trayOpen, setTrayOpen] = useState(false);
    const [selected, setSelected] = useState<Set<string>>(new Set());
    const [historyOpen, setHistoryOpen] = useState(false);
    const [loading, setLoading] = useState(true);
    const [disabled, setDisabled] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [draft, setDraft] = useState("");
    const [streaming, setStreaming] = useState(false);
    const [busy, setBusy] = useState(false);
    const [activityOpenId, setActivityOpenId] = useState<string | null>(null);
    const [reauth, setReauth] = useState<ReauthState>(EMPTY_REAUTH);

    const awaitingApproval = tray.some((item) => item.state === "pending");
    const mascot = useAssistantMascot({
        disabled,
        streaming,
        busy: busy || reauth.busy,
        awaitingApproval: awaitingApproval || reauth.open,
        risky: tray.some((item) => item.state === "pending" && item.destructive),
        draft,
        routeId,
    });
    const { wrote, tool: usedTool, clearTools, acted, react } = mascot;

    const activeIdRef = useRef<string | null>(null);
    const turnRef = useRef<string | null>(null);
    const abortRef = useRef<AbortController | null>(null);
    const sendingRef = useRef(false);
    const streamingRef = useRef(false);
    const pausedRef = useRef(pause.paused);
    const messagesRef = useRef(messages);
    const consumedPrompts = useRef<Set<string>>(new Set());

    useEffect(() => {
        pausedRef.current = pause.paused;
    }, [pause.paused]);

    useEffect(() => {
        messagesRef.current = messages;
    }, [messages]);

    useEffect(() => {
        streamingRef.current = streaming;
    }, [streaming]);

    useEffect(() => {
        activeIdRef.current = activeId;
    }, [activeId]);

    useEffect(() => {
        if (error !== null) react("error");
    }, [error, react]);

    useEffect(() => {
        if (!loading && !disabled) lastThreadByOrg.set(orgId, activeId);
    }, [activeId, disabled, loading, orgId]);

    const pauseController = useMemo<PauseController>(
        () =>
            ({
                get paused() {
                    return pausedRef.current;
                },
            }) as PauseController,
        [],
    );

    useEffect(() => {
        let alive = true;
        setLoading(true);
        listThreads(orgId)
            .then((list) => {
                if (!alive) return;
                setThreads(list.items);
                setDisabled(false);
                setActiveId((current) => {
                    if (current !== null) return current;
                    if (lastThreadByOrg.has(orgId)) {
                        const remembered = lastThreadByOrg.get(orgId) ?? null;
                        if (remembered === null || list.items.some((item) => item.id === remembered)) {
                            return remembered;
                        }
                    }
                    return list.items[0]?.id ?? null;
                });
            })
            .catch((failure: unknown) => {
                if (!alive) return;
                if (failure instanceof ApiError && failure.status === 404) {
                    setDisabled(true);
                } else {
                    setError(t("assistant.error"));
                }
            })
            .finally(() => {
                if (alive) setLoading(false);
            });
        return () => {
            alive = false;
        };
    }, [orgId, t]);

    useEffect(() => {
        if (activeId === null) {
            setTray([]);
            setSelected(new Set());
            return;
        }
        let alive = true;
        listTray(orgId, activeId)
            .then((list) => {
                if (!alive) return;
                setTray(list.items);
                setSelected(new Set(list.items.filter((item) => item.state === "pending").map((item) => item.id)));
            })
            .catch(() => {
                if (alive) setTray([]);
            });
        return () => {
            alive = false;
        };
    }, [orgId, activeId]);

    const appendMessages = useCallback((threadId: string, next: AssistantChatMessage[]) => {
        setMessages((previous) => ({
            ...previous,
            [threadId]: [...(previous[threadId] ?? []), ...next],
        }));
    }, []);

    const patchMessage = useCallback(
        (
            threadId: string,
            messageId: string,
            patch:
                | Partial<AssistantChatMessage>
                | ((message: AssistantChatMessage) => AssistantChatMessage),
        ) => {
            setMessages((previous) => {
                const list = previous[threadId];
                if (list === undefined) return previous;
                return {
                    ...previous,
                    [threadId]: list.map((message) => {
                        if (message.id !== messageId) return message;
                        return typeof patch === "function"
                            ? patch(message)
                            : { ...message, ...patch };
                    }),
                };
            });
        },
        [],
    );

    const stop = useCallback(async () => {
        if (!streamingRef.current) return;
        const turn = turnRef.current;
        const threadId = activeIdRef.current;
        abortRef.current?.abort();
        abortRef.current = null;
        streamingRef.current = false;
        turnRef.current = null;
        setStreaming(false);
        clearTools();
        if (threadId !== null) {
            const list = messagesRef.current[threadId] ?? [];
            const pending = [...list].reverse().find((message) => message.pending === true);
            if (pending !== undefined) patchMessage(threadId, pending.id, { pending: false });
            appendMessages(threadId, [
                {
                    id: `system-stopped-${Date.now()}`,
                    role: "system",
                    text: t("assistant.stopped"),
                    createdAt: Date.now(),
                },
            ]);
        }
        if (turn !== null) {
            try {
                await cancelTurn(orgId, turn);
            } catch {
                return;
            }
        }
    }, [appendMessages, clearTools, orgId, patchMessage, t]);

    useEffect(() => {
        const onKey = (event: KeyboardEvent) => {
            if (event.key !== "Escape") return;
            if (!streamingRef.current) return;
            event.preventDefault();
            void stop();
        };
        window.addEventListener("keydown", onKey);
        return () => window.removeEventListener("keydown", onKey);
    }, [stop]);

    const runUiRequest = useCallback(
        async (
            threadId: string,
            messageId: string,
            callId: string,
            actions: ExecutorAction[],
            turnId: string | null,
        ) => {
            const read = actions.map(readActionOf).find((action) => action !== undefined);
            acted(read === undefined ? "using" : "reading");
            if (read !== undefined) {
                const current = { route: routeId, level, scope: scope };
                const answer =
                    read.screen === true
                        ? snapshotFor(current, registry)
                        : read.id !== undefined
                          ? readAffordanceFor(read.id, registry)
                          : undefined;
                if (turnId !== null) {
                    try {
                        await sendUiResults(orgId, turnId, {
                            call_id: callId,
                            outcome: answer === undefined ? "unavailable" : "ok",
                            snapshot_diff: answer ?? null,
                            error: null,
                        });
                    } catch {
                        setError(t("assistant.error"));
                    }
                }
                return;
            }
            const executor = new ActionExecutor(registry, {
                screen: { route: routeId, level, scope: scope },
                pause: pauseController,
                currentRoute: () => routeId,
                waitFor: (screen) => screen === routeId,
                navigate: onNavigate,
            });
            let result: ExecutorResult;
            try {
                result = await executor.run(actions);
            } catch {
                result = { outcome: "stale", snapshotDiff: "", failedAt: 0 };
            }
            patchMessage(threadId, messageId, (message) => ({
                ...message,
                steps: [...(message.steps ?? []), ...actions.map((action) => describeStep(action, t))],
            }));
            if (result.trayCandidate !== undefined && result.trayCandidate.summary !== "") {
                try {
                    const item = await createTrayItem(orgId, threadId, {
                        summary: result.trayCandidate.summary,
                        diff: result.trayCandidate.diff,
                        risk: result.trayCandidate.risk,
                        destructive: result.trayCandidate.destructive,
                        affordanceId: result.trayCandidate.affordanceId,
                        turnId: turnId,
                    });
                    setTray((previous) =>
                        previous.some((entry) => entry.id === item.id)
                            ? previous
                            : [...previous, item],
                    );
                } catch {
                    setError(t("assistant.error"));
                }
            }
            const turn = turnId;
            if (turn !== null) {
                try {
                    await sendUiResults(orgId, turn, {
                        call_id: callId,
                        outcome: result.outcome === "paused" ? "stale" : result.outcome,
                        snapshot_diff: result.snapshotDiff,
                        error:
                            result.failedAt === undefined
                                ? null
                                : { index: result.failedAt },
                    });
                } catch {
                    setError(t("assistant.error"));
                }
            }
        },
        [acted, level, onNavigate, orgId, patchMessage, pauseController, registry, routeId, scope, t],
    );

    const handleEvent = useCallback(
        (threadId: string, messageId: string, event: AssistantStreamEvent) => {
            switch (event.type) {
                case "message.start":
                    turnRef.current = event.turnId;
                    break;
                case "message.text":
                    wrote();
                    patchMessage(threadId, messageId, (message) => ({
                        ...message,
                        text: `${message.text}${event.delta}`,
                    }));
                    break;
                case "ui.request":
                    void runUiRequest(
                        threadId,
                        messageId,
                        event.callId,
                        event.actions,
                        turnRef.current,
                    );
                    break;
                case "tray.update":
                    setTray(event.items);
                    if (event.items.some((item) => item.state === "refused")) react("declined");
                    setSelected(
                        new Set(
                            event.items
                                .filter((item) => item.state === "pending")
                                .map((item) => item.id),
                        ),
                    );
                    break;
                case "message.end":
                    patchMessage(threadId, messageId, (message) => ({
                        ...message,
                        pending: false,
                        resources: event.resources ?? message.resources,
                    }));
                    setStreaming(false);
                    streamingRef.current = false;
                    turnRef.current = null;
                    react("done");
                    break;
                case "error":
                    setError(event.message === "" ? t("assistant.error") : event.message);
                    patchMessage(threadId, messageId, { pending: false });
                    setStreaming(false);
                    streamingRef.current = false;
                    turnRef.current = null;
                    break;
            }
        },
        [patchMessage, react, runUiRequest, t, wrote],
    );

    const send = useCallback(
        async (text: string): Promise<boolean> => {
            const content = text.trim();
            if (content === "" || sendingRef.current || disabled) return false;
            sendingRef.current = true;
            pause.resume();
            setError(null);
            let threadId = activeIdRef.current;
            try {
                let first = false;
                if (threadId === null) {
                    const thread = await createThread(orgId);
                    threadId = thread.id;
                    setThreads((previous) => [thread, ...previous]);
                    setActiveId(thread.id);
                    activeIdRef.current = thread.id;
                    first = true;
                }
                const currentThread: string = threadId;
                const history = messagesRef.current[currentThread] ?? [];
                const context =
                    history.length === 0
                        ? snapshotFor({ route: routeId, level, scope: scope }, registry)
                        : undefined;
                const clientId = newClientMessageId();
                const now = Date.now();
                const assistantId = `assistant-${clientId}`;
                appendMessages(currentThread, [
                    { id: `user-${clientId}`, role: "user", text: content, createdAt: now },
                    {
                        id: assistantId,
                        role: "assistant",
                        text: "",
                        createdAt: now,
                        pending: true,
                        steps: [],
                    },
                ]);
                setDraft("");
                clearTools();
                setStreaming(true);
                streamingRef.current = true;
                turnRef.current = null;
                const controller = new AbortController();
                abortRef.current = controller;
                await sendMessage(orgId, currentThread, content, clientId, {
                    signal: controller.signal,
                    context: first || context !== undefined ? context : undefined,
                    onEvent: (event) => handleEvent(currentThread, assistantId, event),
                    onTool: (event) => {
                        if (controller.signal.aborted || !streamingRef.current) return;
                        if (activeIdRef.current === currentThread) usedTool(event);
                    },
                });
                return true;
            } catch (failure) {
                if (!(failure instanceof DOMException && failure.name === "AbortError")) {
                    setError(t("assistant.error"));
                    const currentThread = threadId;
                    if (currentThread !== null) {
                        const list = messagesRef.current[currentThread] ?? [];
                        const pending = [...list].reverse().find((message) => message.pending === true);
                        if (pending !== undefined) {
                            patchMessage(currentThread, pending.id, { pending: false });
                        }
                    }
                }
                return false;
            } finally {
                sendingRef.current = false;
                streamingRef.current = false;
                setStreaming(false);
                turnRef.current = null;
                abortRef.current = null;
            }
        },
        [
            appendMessages,
            clearTools,
            disabled,
            handleEvent,
            level,
            orgId,
            patchMessage,
            pause,
            registry,
            routeId,
            scope,
            t,
            usedTool,
        ],
    );

    useEffect(() => {
        if (pendingPrompt === null || pendingPrompt === undefined) return;
        if (pendingPrompt.text.trim() === "") return;
        if (consumedPrompts.current.has(pendingPrompt.id)) return;
        if (loading || disabled || streaming || sendingRef.current) return;
        consumedPrompts.current.add(pendingPrompt.id);
        void send(pendingPrompt.text);
        onPromptConsumed?.(pendingPrompt.id);
    }, [disabled, loading, onPromptConsumed, pendingPrompt, send, streaming]);

    const approve = useCallback(
        async (ids: string[], authTime?: number | null): Promise<boolean> => {
            const threadId = activeIdRef.current;
            if (threadId === null || ids.length === 0) return false;
            setBusy(true);
            setError(null);
            try {
                const result = await approveTray(orgId, threadId, ids, authTime ?? null);
                setTray(result.items);
                setSelected(
                    new Set(
                        result.items
                            .filter((item) => item.state === "pending")
                            .map((item) => item.id),
                    ),
                );
                if (result.stale > 0) react("error");
                else if (result.applied > 0) react("done", result.applied);
                if (result.applied > 0) {
                    appendMessages(threadId, [
                        {
                            id: `system-applied-${Date.now()}`,
                            role: "system",
                            text:
                                result.applied === 1
                                    ? t("assistant.appliedOne")
                                    : t("assistant.appliedMany", { count: result.applied }),
                            createdAt: Date.now(),
                        },
                    ]);
                }
                if (result.stale > 0) {
                    appendMessages(threadId, [
                        {
                            id: `system-stale-${Date.now()}`,
                            role: "system",
                            text: t("assistant.trayStale"),
                            createdAt: Date.now(),
                        },
                    ]);
                }
                setTrayOpen(false);
                setReauth(EMPTY_REAUTH);
                return true;
            } catch (failure) {
                if (isReauthRequired(failure)) {
                    setReauth({ open: true, ids: ids, error: null, busy: false });
                } else {
                    setError(t("assistant.error"));
                }
                return false;
            } finally {
                setBusy(false);
            }
        },
        [appendMessages, orgId, react, t],
    );

    const reauthenticate = useCallback(
        async (email: string, password: string) => {
            const ids = reauth.ids;
            setReauth((current) => ({ ...current, busy: true, error: null }));
            try {
                const proof = await reauthenticateHuman(email, password, "elevated");
                const authTime = reauthAuthTime(proof.auth_time);
                setReauth(EMPTY_REAUTH);
                await approve(ids, authTime);
            } catch {
                setReauth((current) => ({
                    ...current,
                    busy: false,
                    error: t("assistant.reauthFailed"),
                }));
            }
        },
        [approve, reauth.ids, t],
    );

    const startNew = useCallback(() => {
        clearTools();
        setActiveId(null);
        activeIdRef.current = null;
        setTray([]);
        setSelected(new Set());
        setHistoryOpen(false);
        setDraft("");
        setError(null);
        setReauth(EMPTY_REAUTH);
        setActivityOpenId(null);
    }, [clearTools]);

    const selectThread = useCallback((thread: AssistantThreadRecord) => {
        clearTools();
        setActiveId(thread.id);
        activeIdRef.current = thread.id;
        setHistoryOpen(false);
        setError(null);
        setReauth(EMPTY_REAUTH);
    }, [clearTools]);

    const activeMessages = activeId === null ? [] : (messages[activeId] ?? []);

    const toggleSelected = useCallback(
        (id: string) => {
            if (selected.has(id)) react("declined");
            setSelected((previous) => {
                const next = new Set(previous);
                if (next.has(id)) next.delete(id);
                else next.add(id);
                return next;
            });
        },
        [react, selected],
    );

    const toggleAll = useCallback(
        (checked: boolean) => {
            setSelected(
                new Set(
                    checked
                        ? tray
                              .filter((item) => item.state === "pending")
                              .map((item) => item.id)
                        : [],
                ),
            );
        },
        [tray],
    );

    const mascotLabel = mascotLabelFor(mascot.state);
    const mascotProps = {
        state: mascot.state,
        topic: mascot.topic,
        moment: mascot.moment,
        cues: mascot.cues,
        label: mascotLabel === null ? undefined : t(mascotLabel),
    };

    return (
        <div className={`poph-assistant poph-assistant--${variant}`}>
            <AssistantHeader
                historyOpen={historyOpen}
                onToggleHistory={() => setHistoryOpen((value) => !value)}
                onNew={startNew}
                onClose={onClose}
                mascot={{ ...mascotProps, active: historyOpen || activeMessages.length > 0 }}
            />

            {historyOpen ? (
                <AssistantHistory
                    threads={threads}
                    activeId={activeId}
                    loading={loading}
                    onSelect={selectThread}
                />
            ) : (
                <>
                    <AssistantThread
                        messages={activeMessages}
                        mascot={mascotProps}
                        activityOpenId={activityOpenId}
                        onToggleActivity={(id) =>
                            setActivityOpenId((current) => (current === id ? null : id))
                        }
                    />
                    {disabled ? (
                        <div className="poph-assistant__disabled" role="status">
                            <p className="poph-assistant__empty-title">{t("assistant.disabledTitle")}</p>
                            <p className="poph-assistant__empty-text">{t("assistant.disabledDescription")}</p>
                        </div>
                    ) : (
                        <>
                            <AssistantTray
                                items={tray}
                                open={trayOpen}
                                selected={selected}
                                busy={busy}
                                reauthOpen={reauth.open}
                                reauthError={reauth.error}
                                reauthBusy={reauth.busy}
                                defaultEmail={defaultEmail}
                                onOpenChange={setTrayOpen}
                                onToggle={toggleSelected}
                                onToggleAll={toggleAll}
                                onApprove={(ids) => void approve(ids)}
                                onReauth={(email, password) => void reauthenticate(email, password)}
                                onReauthCancel={() => setReauth(EMPTY_REAUTH)}
                            />
                            {error !== null && (
                                <p className="poph-assistant__error" role="alert">
                                    {error}
                                </p>
                            )}
                            <AssistantChips
                                routeId={routeId}
                                disabled={loading}
                                onPick={(prompt) => setDraft(prompt)}
                            />
                            <AssistantComposer
                                value={draft}
                                streaming={streaming}
                                disabled={loading}
                                onValueChange={setDraft}
                                onSend={send}
                                onStop={() => void stop()}
                            />
                        </>
                    )}
                </>
            )}
        </div>
    );
}

export function AssistantPanel(props: AssistantPanelProps) {
    return (
        <AffordanceProvider registry={props.registry} pause={props.pause}>
            <AssistantPanelView {...props} />
        </AffordanceProvider>
    );
}

export type { AssistantResource };
