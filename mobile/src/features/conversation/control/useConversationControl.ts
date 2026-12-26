import { useCallback, useEffect, useRef, useState } from "react";
import { request } from "@console/api/client";
import type { ConversationMessage, SentMessage } from "@console/api/conversation";
import {
    handbackConversation,
    loadConversation,
    messagesPath,
    takeoverConversation,
} from "@console/api/conversation";
import type { InboxConversation } from "@console/api/inbox";
import { listStructure } from "@console/api/structure";
import {
    canReopenBySending,
    conversationActionErrorKey,
    conversationOwner,
    isAiActive,
    isVersionConflict,
    newClientMessageId,
    type ConversationAbilities,
} from "@console/components/inbox/conversationData";
import type { ReplyTarget } from "@console/replies/types";
import { useI18n } from "../../../i18n";
import { memberLineOwner, memberLineOwnerId, useOrgPeople } from "../../inbox";
import type { AttachmentUploadRequest } from "../../messaging/AttachmentTray";
import { uploadConversationAttachment } from "../../messaging/attachmentUpload";
import {
    clearComposerDraft,
    composerDraftForKey,
    storeComposerDraft,
    type ComposerDraft,
} from "../composer/composerState";

export type ConversationOwner = "human" | "ai" | "queue" | "closed";

export type OptimisticMessage = {
    id: string;
    text: string;
    status: "sending" | "failed";
    reply?: ReplyTarget | null;
};

type SendHumanInput = {
    text: string;
    clientMessageId: string;
    ifMatch?: number;
    replyToMessageId?: string | null;
};

async function sendHumanMessageWithReply(
    org: string,
    conversationId: string,
    input: SendHumanInput,
): Promise<SentMessage> {
    const body: Record<string, unknown> = {
        text: input.text,
        client_message_id: input.clientMessageId,
        attachment_ids: [],
    };
    if (input.replyToMessageId !== undefined && input.replyToMessageId !== null && input.replyToMessageId !== "") {
        body.reply_to_message_id = input.replyToMessageId;
    }
    return request<SentMessage>(messagesPath(org, conversationId), {
        method: "POST",
        headers:
            input.ifMatch === undefined ? undefined : { "if-match": String(input.ifMatch) },
        body: JSON.stringify(body),
    });
}

function isReplyTargetNotFound(error: unknown): boolean {
    const record = error as { code?: unknown } | null;
    return record?.code === "reply_target_not_found";
}

export type ConversationControlInput = {
    orgId: string;
    conversationId: string;
    conversation: InboxConversation | null;
    actorName: string;
    abilities: ConversationAbilities;
    onConversationChange: (conversation: InboxConversation) => void;
    onMessageSent: (message: ConversationMessage) => void;
    onRefresh: () => void;
};

export type ConversationControl = {
    orgId: string;
    conversationId: string;
    conversation: InboxConversation | null;
    owner: ConversationOwner;
    agentName: string;
    actorName: string;
    departmentName: string;
    memberLabel: string | null;
    abilities: ConversationAbilities;
    agentId: string | null;
    agentAvatarVersion: string | null;
    agentAvatarBorderColor: string | null;
    busy: boolean;
    actionError: string | null;
    handbackOpen: boolean;
    handbackBusy: boolean;
    takeover: () => void;
    requestHandback: () => void;
    closeHandback: () => void;
    confirmHandback: () => void;
    draft: string;
    setDraft: (value: string) => void;
    replyTarget: ReplyTarget | null;
    replyFocusRequest: number;
    setReplyTarget: (target: ReplyTarget | null) => void;
    clearReplyTarget: () => void;
    consumeReplyTarget: (messageId: string) => void;
    sending: boolean;
    sendError: string | null;
    conflict: boolean;
    reopened: boolean;
    optimistic: OptimisticMessage[];
    send: (text: string) => void;
    uploadFile: (request: AttachmentUploadRequest) => Promise<void>;
    retry: (id: string) => void;
    reloadAfterConflict: () => void;
    canReply: boolean;
    closed: boolean;
    reopenOnSend: boolean;
    aiActive: boolean;
    channel: string | null;
};

type PendingAction = "takeover" | "handback" | null;

function composerLockedFor(
    abilities: ConversationAbilities,
    conversation: InboxConversation,
    reopenOnSend: boolean,
): boolean {
    return !abilities.canReply || (conversation.status === "closed" && !reopenOnSend);
}

export function useConversationControl({
    orgId,
    conversationId,
    conversation,
    actorName,
    abilities,
    onConversationChange,
    onMessageSent,
    onRefresh,
}: ConversationControlInput): ConversationControl {
    const { translate } = useI18n();
    const [draftState, setDraftState] = useState<ComposerDraft>(() =>
        composerDraftForKey(conversationId),
    );
    const conversationIdRef = useRef(conversationId);
    conversationIdRef.current = conversationId;
    const draft = draftState.text;
    const replyTarget = draftState.reply;
    const replyTargetRef = useRef<ReplyTarget | null>(replyTarget);
    replyTargetRef.current = replyTarget;
    const [replyFocusRequest, setReplyFocusRequest] = useState(0);
    const loadedConversationRef = useRef(conversationId);

    const updateDraft = useCallback(
        (updater: (current: ComposerDraft) => ComposerDraft) => {
            setDraftState((current) => {
                const next = updater(current);
                storeComposerDraft(conversationIdRef.current, next);
                return next;
            });
        },
        [],
    );

    const setDraft = useCallback(
        (value: string) => {
            updateDraft((current) => ({ ...current, text: value }));
        },
        [updateDraft],
    );

    const clear = useCallback(() => {
        clearComposerDraft(conversationIdRef.current);
        replyTargetRef.current = null;
        setDraftState({ text: "", reply: null });
    }, []);

    const setReplyTarget = useCallback(
        (target: ReplyTarget | null) => {
            replyTargetRef.current = target;
            if (target !== null) setReplyFocusRequest((current) => current + 1);
            updateDraft((current) => ({ ...current, reply: target }));
        },
        [updateDraft],
    );

    const clearReplyTarget = useCallback(() => {
        replyTargetRef.current = null;
        updateDraft((current) => ({ ...current, reply: null }));
    }, [updateDraft]);

    const consumeReplyTarget = useCallback(
        (messageId: string) => {
            if (
                replyTargetRef.current !== null &&
                replyTargetRef.current.message_id === messageId
            ) {
                replyTargetRef.current = null;
            }
            updateDraft((current) =>
                current.reply !== null && current.reply.message_id === messageId
                    ? { ...current, reply: null }
                    : current,
            );
        },
        [updateDraft],
    );
    const owner = conversationOwner(
        conversation?.status ?? "open",
        conversation?.assignee_id ?? null,
    );
    const aiActive =
        conversation !== null &&
        conversation.agent_id !== null &&
        isAiActive(conversation.status, conversation.assignee_id);
    const reopenOnSend =
        conversation !== null &&
        canReopenBySending(conversation.status, conversation.channel, abilities);
    const versionRef = useRef(conversation?.version ?? 0);
    if (conversation !== null) versionRef.current = conversation.version;
    const sendingRef = useRef(false);
    const sequenceRef = useRef(0);
    const clientIdsRef = useRef(new Map<string, string>());
    const mountedRef = useRef(true);

    const [sending, setSending] = useState(false);
    const [sendError, setSendError] = useState<string | null>(null);
    const [conflict, setConflict] = useState(false);
    const [optimistic, setOptimistic] = useState<OptimisticMessage[]>([]);
    const [reopened, setReopened] = useState(false);
    const [pendingAction, setPendingAction] = useState<PendingAction>(null);
    const [actionError, setActionError] = useState<string | null>(null);
    const [handbackOpen, setHandbackOpen] = useState(false);
    const [departmentName, setDepartmentName] = useState("");

    useEffect(() => {
        mountedRef.current = true;
        return () => {
            mountedRef.current = false;
        };
    }, []);

    useEffect(() => {
        const switched = loadedConversationRef.current !== conversationId;
        loadedConversationRef.current = conversationId;
        const stored = composerDraftForKey(conversationId);
        replyTargetRef.current = stored.reply;
        setDraftState(stored);
        if (switched && stored.reply !== null) {
            setReplyFocusRequest((current) => current + 1);
        }
        setSendError(null);
        setConflict(false);
        setOptimistic([]);
        setReopened(false);
        setActionError(null);
        setHandbackOpen(false);
        clientIdsRef.current.clear();
    }, [conversationId]);

    const departmentId = conversation?.target_department_id ?? null;
    useEffect(() => {
        if (departmentId === null || departmentId === "") {
            setDepartmentName("");
            return;
        }
        let active = true;
        void listStructure("department", orgId)
            .then((items) => {
                if (!active) return;
                const found = items.find(
                    (item) => (item as { id?: unknown }).id === departmentId,
                ) as { name?: unknown } | undefined;
                setDepartmentName(
                    found !== undefined && typeof found.name === "string" ? found.name : "",
                );
            })
            .catch(() => {
                if (active) setDepartmentName("");
            });
        return () => {
            active = false;
        };
    }, [orgId, departmentId]);

    const deliver = useCallback(
        async (item: OptimisticMessage): Promise<void> => {
            const clientMessageId =
                clientIdsRef.current.get(item.id) ?? newClientMessageId();
            clientIdsRef.current.set(item.id, clientMessageId);
            sendingRef.current = true;
            setSending(true);
            setSendError(null);
            setConflict(false);
            setReopened(false);
            setOptimistic((previous) => {
                const found = previous.some((entry) => entry.id === item.id);
                if (found) {
                    return previous.map((entry) =>
                        entry.id === item.id ? { ...entry, status: "sending" } : entry,
                    );
                }
                return [...previous, { ...item, status: "sending" }];
            });
            try {
                const sent = await sendHumanMessageWithReply(orgId, conversationId, {
                    text: item.text,
                    clientMessageId,
                    ifMatch: versionRef.current,
                    replyToMessageId: item.reply?.message_id ?? null,
                });
                clientIdsRef.current.delete(item.id);
                if (!mountedRef.current) return;
                versionRef.current = sent.conversation.version;
                setOptimistic((previous) => previous.filter((entry) => entry.id !== item.id));
                setReopened(sent.reopened === true);
                onMessageSent(sent.message);
                onConversationChange(sent.conversation);
                onRefresh();
            } catch (failure) {
                if (!mountedRef.current) return;
                if (isVersionConflict(failure)) {
                    clientIdsRef.current.delete(item.id);
                    setOptimistic((previous) =>
                        previous.filter((entry) => entry.id !== item.id),
                    );
                    setConflict(true);
                    updateDraft(() => ({ text: item.text, reply: item.reply ?? null }));
                } else if (isReplyTargetNotFound(failure)) {
                    clientIdsRef.current.delete(item.id);
                    setOptimistic((previous) =>
                        previous.filter((entry) => entry.id !== item.id),
                    );
                    updateDraft(() => ({ text: item.text, reply: null }));
                    setSendError(translate("conversation.reply.targetGone"));
                } else {
                    setSendError(translate("conversation.sendFailed"));
                    setOptimistic((previous) =>
                        previous.map((entry) =>
                            entry.id === item.id ? { ...entry, status: "failed" } : entry,
                        ),
                    );
                }
            } finally {
                sendingRef.current = false;
                if (mountedRef.current) setSending(false);
            }
        },
        [
            conversationId,
            onConversationChange,
            onMessageSent,
            onRefresh,
            orgId,
            translate,
            updateDraft,
        ],
    );

    const send = useCallback(
        (text: string): void => {
            const clean = text.trim();
            if (clean === "") return;
            if (sendingRef.current) return;
            if (conversation === null) return;
            if (composerLockedFor(abilities, conversation, reopenOnSend)) return;
            sequenceRef.current += 1;
            const item: OptimisticMessage = {
                id: `out:${sequenceRef.current}`,
                text: clean,
                status: "sending",
                reply: replyTargetRef.current,
            };
            clear();
            void deliver(item);
        },
        [abilities, clear, conversation, deliver, reopenOnSend],
    );

    const retry = useCallback(
        (id: string): void => {
            if (sendingRef.current) return;
            const item = optimistic.find((entry) => entry.id === id);
            if (item === undefined || item.status !== "failed") return;
            void deliver(item);
        },
        [deliver, optimistic],
    );

    const uploadFile = useCallback(
        async (request: AttachmentUploadRequest): Promise<void> => {
            setSendError(null);
            setConflict(false);
            setReopened(false);
            try {
                const sent = await uploadConversationAttachment({
                    orgId,
                    conversationId,
                    file: request.file,
                    clientMessageId: request.clientMessageId,
                    caption: request.caption,
                    ifMatch: versionRef.current,
                    onProgress: request.onProgress,
                    signal: request.signal,
                    replyToMessageId: request.replyToMessageId ?? null,
                });
                if (!mountedRef.current) return;
                if (request.replyToMessageId !== undefined && request.replyToMessageId !== null) {
                    consumeReplyTarget(request.replyToMessageId);
                }
                versionRef.current = sent.conversation.version;
                setReopened(sent.reopened === true);
                onMessageSent(sent.message);
                onConversationChange(sent.conversation);
                onRefresh();
            } catch (failure) {
                if (mountedRef.current && isVersionConflict(failure)) {
                    setConflict(true);
                }
                throw failure;
            }
        },
        [conversationId, consumeReplyTarget, onConversationChange, onMessageSent, onRefresh, orgId],
    );

    const reloadAfterConflict = useCallback((): void => {
        setConflict(false);
        setSendError(null);
        void loadConversation(orgId, conversationId)
            .then((fresh) => {
                if (!mountedRef.current) return;
                versionRef.current = fresh.version;
                onConversationChange(fresh);
            })
            .catch(() => {
                if (mountedRef.current) {
                    setSendError(translate("conversation.actionFailed"));
                }
            });
        onRefresh();
    }, [conversationId, onConversationChange, onRefresh, orgId, translate]);

    const takeover = useCallback((): void => {
        if (pendingAction !== null) return;
        setPendingAction("takeover");
        setActionError(null);
        void (async () => {
            try {
                const next = await takeoverConversation(orgId, conversationId);
                if (!mountedRef.current) return;
                versionRef.current = next.version;
                onConversationChange(next);
                onRefresh();
            } catch (failure) {
                if (mountedRef.current) {
                    setActionError(translate(conversationActionErrorKey(failure)));
                }
            } finally {
                if (mountedRef.current) setPendingAction(null);
            }
        })();
    }, [conversationId, onConversationChange, onRefresh, orgId, pendingAction, translate]);

    const handback = useCallback((): void => {
        if (pendingAction !== null) return;
        setPendingAction("handback");
        setActionError(null);
        void (async () => {
            try {
                const next = await handbackConversation(orgId, conversationId);
                if (!mountedRef.current) return;
                versionRef.current = next.version;
                onConversationChange(next);
                onRefresh();
                setHandbackOpen(false);
            } catch (failure) {
                if (mountedRef.current) {
                    setActionError(translate(conversationActionErrorKey(failure)));
                }
            } finally {
                if (mountedRef.current) setPendingAction(null);
            }
        })();
    }, [conversationId, onConversationChange, onRefresh, orgId, pendingAction, translate]);

    const requestHandback = useCallback((): void => {
        setActionError(null);
        setHandbackOpen(true);
    }, []);

    const closeHandback = useCallback((): void => {
        if (pendingAction === "handback") return;
        setHandbackOpen(false);
        setActionError(null);
    }, [pendingAction]);

    const agentName =
        conversation === null || conversation.agent_id === null
            ? ""
            : (conversation.agent_name?.trim() || conversation.agent?.name?.trim() || "");

    const people = useOrgPeople(
        orgId,
        conversation !== null && memberLineOwnerId(conversation) !== null,
    );
    const memberOwner = conversation === null ? null : memberLineOwner(conversation, people);
    const memberLabel =
        memberOwner === null
            ? null
            : translate("inbox.memberWhatsapp", { name: memberOwner.name });

    return {
        orgId,
        conversationId,
        conversation,
        owner,
        agentName,
        actorName,
        departmentName,
        memberLabel,
        abilities,
        agentId: conversation?.agent_id ?? null,
        agentAvatarVersion: conversation?.agent_avatar_version ?? null,
        agentAvatarBorderColor: conversation?.agent_avatar_border_color ?? null,
        busy: pendingAction !== null,
        actionError,
        handbackOpen,
        handbackBusy: pendingAction === "handback",
        takeover,
        requestHandback,
        closeHandback,
        confirmHandback: handback,
        draft,
        setDraft,
        replyTarget,
        replyFocusRequest,
        setReplyTarget,
        clearReplyTarget,
        consumeReplyTarget,
        sending,
        sendError,
        conflict,
        reopened,
        optimistic,
        send,
        uploadFile,
        retry,
        reloadAfterConflict,
        canReply: abilities.canReply,
        closed: conversation?.status === "closed",
        reopenOnSend,
        aiActive,
        channel: conversation?.channel ?? null,
    };
}
