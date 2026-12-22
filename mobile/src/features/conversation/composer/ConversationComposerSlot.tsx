import { useCallback, useEffect, useRef, useState } from "react";
import { View } from "react-native";
import type { ConversationMessage } from "@console/api/conversation";
import {
    handbackConversation,
    loadConversation,
    sendHumanMessage,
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
import { useDraft } from "@console/components/inbox/useDrafts";
import { memberLineOwner, memberLineOwnerId, useOrgPeople } from "../../inbox";
import { useI18n } from "../../../i18n";
import { spacing, useTheme } from "../../../theme";
import { AppText, Button, Sheet } from "../../../ui";
import { ConversationControlStrip } from "../control";
import { ConversationComposer, type OptimisticMessage } from "./ConversationComposer";

export type ConversationComposerSlotProps = {
    orgId: string;
    conversationId: string;
    conversation: InboxConversation;
    actorName: string;
    abilities: ConversationAbilities;
    onConversationChange: (conversation: InboxConversation) => void;
    onMessageSent: (message: ConversationMessage) => void;
    onRefresh: () => void;
};

type PendingAction = "takeover" | "handback" | null;

export function ConversationComposerSlot({
    orgId,
    conversationId,
    conversation,
    actorName,
    abilities,
    onConversationChange,
    onMessageSent,
    onRefresh,
}: ConversationComposerSlotProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const { draft, setDraft, clear } = useDraft(conversationId);
    const owner = conversationOwner(conversation.status, conversation.assignee_id);
    const aiActive =
        conversation.agent_id !== null &&
        isAiActive(conversation.status, conversation.assignee_id);
    const reopenOnSend = canReopenBySending(
        conversation.status,
        conversation.channel,
        abilities,
    );
    const versionRef = useRef(conversation.version);
    versionRef.current = conversation.version;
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
        setSendError(null);
        setConflict(false);
        setOptimistic([]);
        setReopened(false);
        setActionError(null);
        setHandbackOpen(false);
        clientIdsRef.current.clear();
    }, [conversationId]);

    const departmentId = conversation.target_department_id;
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
                const sent = await sendHumanMessage(orgId, conversationId, {
                    text: item.text,
                    clientMessageId,
                    ifMatch: versionRef.current,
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
                    setDraft(item.text);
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
            setDraft,
            translate,
        ],
    );

    const send = useCallback(
        (text: string): void => {
            const clean = text.trim();
            if (clean === "") return;
            if (sendingRef.current) return;
            if (composerLockedFor(abilities, conversation, reopenOnSend)) return;
            sequenceRef.current += 1;
            const item: OptimisticMessage = {
                id: `out:${sequenceRef.current}`,
                text: clean,
                status: "sending",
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

    const takeover = useCallback(async (): Promise<void> => {
        if (pendingAction !== null) return;
        setPendingAction("takeover");
        setActionError(null);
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
    }, [conversationId, onConversationChange, onRefresh, orgId, pendingAction, translate]);

    const handback = useCallback(async (): Promise<void> => {
        if (pendingAction !== null) return;
        setPendingAction("handback");
        setActionError(null);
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
    }, [conversationId, onConversationChange, onRefresh, orgId, pendingAction, translate]);

    const openHandback = useCallback((): void => {
        setActionError(null);
        setHandbackOpen(true);
    }, []);

    const closeHandback = useCallback((): void => {
        if (pendingAction === "handback") return;
        setHandbackOpen(false);
        setActionError(null);
    }, [pendingAction]);

    const agentName =
        conversation.agent_id === null
            ? ""
            : (conversation.agent_name?.trim() ||
              conversation.agent?.name?.trim() ||
              "");

    const people = useOrgPeople(orgId, memberLineOwnerId(conversation) !== null);
    const memberOwner = memberLineOwner(conversation, people);
    const memberLabel =
        memberOwner === null
            ? null
            : translate("inbox.memberWhatsapp", { name: memberOwner.name });

    return (
        <View
            testID="conversation-composer-slot"
            style={{ backgroundColor: tokens.popBg }}
        >
            <ConversationControlStrip
                owner={owner}
                agentName={agentName}
                actorName={actorName}
                departmentName={departmentName}
                abilities={abilities}
                busy={pendingAction !== null}
                orgId={orgId}
                agentId={conversation.agent_id}
                agentAvatarVersion={conversation.agent_avatar_version ?? null}
                agentAvatarBorderColor={conversation.agent_avatar_border_color ?? null}
                memberLabel={memberLabel}
                onTakeover={() => void takeover()}
                onHandback={openHandback}
            />
            {actionError !== null && !handbackOpen ? (
                <View
                    role="alert"
                    accessibilityLiveRegion="assertive"
                    style={{
                        paddingHorizontal: spacing.xl,
                        paddingVertical: spacing.sm,
                    }}
                >
                    <AppText
                        testID="conversation-control-error"
                        variant="bodySm"
                        tone="danger"
                    >
                        {actionError}
                    </AppText>
                </View>
            ) : null}
            <ConversationComposer
                draft={draft}
                onDraftChange={setDraft}
                canReply={abilities.canReply}
                closed={conversation.status === "closed"}
                reopenOnSend={reopenOnSend}
                aiActive={aiActive}
                actorName={actorName}
                sending={sending}
                error={sendError}
                conflict={conflict}
                onReload={reloadAfterConflict}
                channel={conversation.channel}
                optimistic={optimistic}
                onSend={send}
                onRetry={retry}
                reopened={reopened}
            />
            <Sheet
                visible={handbackOpen}
                onClose={closeHandback}
                title={translate("conversation.handbackConfirmTitle")}
                description={translate("conversation.handbackConfirmBody")}
                closeLabel={translate("conversation.closeDialog")}
                testID="conversation-handback-sheet"
                footer={
                    <>
                        <Button
                            testID="conversation-handback-cancel"
                            variant="secondary"
                            size="sm"
                            disabled={pendingAction === "handback"}
                            onPress={closeHandback}
                        >
                            {translate("conversation.cancelAction")}
                        </Button>
                        <Button
                            testID="conversation-handback-confirm"
                            variant="primary"
                            size="sm"
                            loading={pendingAction === "handback"}
                            disabled={pendingAction === "handback"}
                            onPress={() => void handback()}
                        >
                            {translate("conversation.handback")}
                        </Button>
                    </>
                }
            >
                {actionError !== null ? (
                    <View role="alert" accessibilityLiveRegion="assertive">
                        <AppText
                            testID="conversation-handback-error"
                            variant="bodySm"
                            tone="danger"
                        >
                            {actionError}
                        </AppText>
                    </View>
                ) : null}
            </Sheet>
        </View>
    );
}

function composerLockedFor(
    abilities: ConversationAbilities,
    conversation: InboxConversation,
    reopenOnSend: boolean,
): boolean {
    return (
        !abilities.canReply ||
        (conversation.status === "closed" && !reopenOnSend)
    );
}
