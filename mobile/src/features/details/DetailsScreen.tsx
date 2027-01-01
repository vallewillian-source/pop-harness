import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { View } from "react-native";
import {
    ORG_EVENT_ASSIGNMENT_CHANGED,
    ORG_EVENT_CONVERSATION_UPDATED,
} from "@console/api/events";
import {
    assignConversation,
    closeConversation,
    reopenConversation,
    transferConversation,
} from "@console/api/conversation";
import type { InboxConversation } from "@console/api/inbox";
import {
    conversationActionErrorKey,
    conversationOwner,
} from "@console/components/inbox/conversationData";
import {
    conversationAbilitiesFor,
    isPersonalConversation,
} from "../conversation/personalConversation";
import {
    useConversationDetail,
    useConversationMessages,
} from "@console/components/inbox/useConversation";
import { useI18n } from "../../i18n";
import { useSession } from "../../session";
import { useOrgEventsContext } from "../../shell";
import { spacing } from "../../theme";
import { Button, EmptyState, Screen, Skeleton, Surface } from "../../ui";
import { AskBotButton, channelLabelKey } from "../conversation/header";
import { DetailsContactSection } from "./DetailsContactSection";
import { DetailsContextSection } from "./DetailsContextSection";
import { DetailsControlSection } from "./DetailsControlSection";
import { DetailsTechnicalSection } from "./DetailsTechnicalSection";
import {
    attachmentsFromMessages,
    ownerCard,
    viaNumberFor,
} from "./detailsData";
import {
    useDepartments,
    useMemberLineOwner,
    useMembers,
    useWhatsappNumbers,
} from "./detailsHooks";

export type DetailsScreenProps = {
    orgId: string;
    conversationId: string;
    onBack: () => void;
};

const DETAIL_RELOAD_MS = 200;

export function DetailsScreen({ orgId, conversationId, onBack }: DetailsScreenProps) {
    const { translate } = useI18n();
    const { session, canWrite } = useSession();
    const actorId = session?.user?.id ?? null;
    const actorName = session?.user?.display_name ?? "";
    const detail = useConversationDetail(orgId, conversationId);
    const conversation = detail.conversation;
    const messageState = useConversationMessages(orgId, conversationId);
    const { events, lastEventId, openGeneration } = useOrgEventsContext();
    const personal = isPersonalConversation(conversation);
    const abilities = conversationAbilitiesFor(
        session?.role ?? null,
        canWrite,
        conversation?.agent_id,
        personal,
    );
    const owner = conversationOwner(
        conversation?.status ?? "open",
        conversation?.assignee_id ?? null,
    );
    const closed = owner === "closed";
    const { departments, refresh: refreshDepartments } = useDepartments(orgId);
    const whatsappNumbers = useWhatsappNumbers(orgId);
    const memberOwner = useMemberLineOwner(orgId, conversation);
    const { members, refresh: refreshMembers } = useMembers(
        orgId,
        conversation?.target_department_id ?? null,
        abilities.canAssignOthers && conversation !== null,
    );
    const attachments = useMemo(
        () => attachmentsFromMessages(messageState.messages),
        [messageState.messages],
    );
    const [busyAction, setBusyAction] = useState<string | null>(null);
    const [actionError, setActionError] = useState<string | null>(null);

    const reloadDetail = detail.reload;
    const detailReloadTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
    const scheduleDetailReload = useCallback(() => {
        if (detailReloadTimer.current !== undefined) {
            clearTimeout(detailReloadTimer.current);
        }
        detailReloadTimer.current = setTimeout(() => {
            detailReloadTimer.current = undefined;
            reloadDetail();
        }, DETAIL_RELOAD_MS);
    }, [reloadDetail]);
    useEffect(
        () => () => {
            if (detailReloadTimer.current !== undefined) {
                clearTimeout(detailReloadTimer.current);
            }
        },
        [],
    );

    const processedEventId = useRef<number>(lastEventId ?? 0);
    const initializedEvents = useRef(false);
    if (!initializedEvents.current) {
        initializedEvents.current = true;
        processedEventId.current = lastEventId ?? 0;
    }
    useEffect(() => {
        const fresh = events.filter((event) => event.id > processedEventId.current);
        if (fresh.length === 0) return;
        processedEventId.current = fresh[fresh.length - 1]?.id ?? processedEventId.current;
        const relevant = fresh.some(
            (event) =>
                event.conversationId === conversationId &&
                (event.kind === ORG_EVENT_CONVERSATION_UPDATED ||
                    event.kind === ORG_EVENT_ASSIGNMENT_CHANGED),
        );
        if (relevant) scheduleDetailReload();
    }, [events, conversationId, scheduleDetailReload]);

    const handledOpen = useRef(openGeneration);
    useEffect(() => {
        if (handledOpen.current === openGeneration) return;
        handledOpen.current = openGeneration;
        if (openGeneration <= 1) return;
        reloadDetail();
    }, [openGeneration, reloadDetail]);

    const apply = detail.apply;
    const runAction = useCallback(
        async (name: string, action: () => Promise<InboxConversation>): Promise<boolean> => {
            setBusyAction(name);
            setActionError(null);
            try {
                const next = await action();
                apply(next);
                return true;
            } catch (failure) {
                setActionError(translate(conversationActionErrorKey(failure)));
                return false;
            } finally {
                setBusyAction(null);
            }
        },
        [apply, translate],
    );

    const transferDepartment = useCallback(
        (departmentId: string | null) =>
            runAction("transfer", () =>
                transferConversation(
                    orgId,
                    conversationId,
                    departmentId,
                    translate("conversation.transferReason"),
                ),
            ),
        [conversationId, orgId, runAction, translate],
    );

    const assignResponsible = useCallback(
        (target: string | null) =>
            runAction("assign", () => assignConversation(orgId, conversationId, target)),
        [conversationId, orgId, runAction],
    );

    const closeCurrent = useCallback((): Promise<boolean> => {
        if (conversation === null) return Promise.resolve(false);
        const version = conversation.version;
        return runAction("close", () =>
            closeConversation(orgId, conversationId, version),
        );
    }, [conversation, conversationId, orgId, runAction]);

    const reopenCurrent = useCallback((): Promise<boolean> => {
        if (conversation === null) return Promise.resolve(false);
        const version = conversation.version;
        return runAction("reopen", () =>
            reopenConversation(orgId, conversationId, version),
        );
    }, [conversation, conversationId, orgId, runAction]);

    const channelKey = conversation === null ? null : channelLabelKey(conversation.channel);
    const channelLabel =
        conversation === null
            ? ""
            : channelKey === null
              ? conversation.channel
              : translate(channelKey);
    const departmentName =
        conversation === null
            ? ""
            : (departments.find(
                  (department) => department.id === conversation.target_department_id,
              )?.name ?? "");
    const ownerInfo =
        conversation === null
            ? null
            : ownerCard({
                  conversation,
                  actorId,
                  actorName,
                  memberOwner,
                  departmentName,
                  translate,
              });
    const viaNumber =
        conversation === null ? undefined : viaNumberFor(conversation, whatsappNumbers);

    if (detail.loading && conversation === null) {
        return (
            <Screen
                testID="conversation-details-placeholder"
                title={translate("conversation.rightTabDetails")}
                onBack={onBack}
                backLabel={translate("conversation.backToConversation")}
            >
                <View
                    testID="conversation-details-loading"
                    accessible
                    accessibilityLabel={translate("conversation.rightTabDetails")}
                    accessibilityState={{ busy: true }}
                    style={{ gap: spacing.lg }}
                >
                    {[0, 1, 2].map((row) => (
                        <Skeleton
                            key={row}
                            width="100%"
                            height={row === 0 ? 96 : 72}
                            radius="card"
                        />
                    ))}
                </View>
            </Screen>
        );
    }

    if (conversation === null || ownerInfo === null) {
        const status = (detail.error as { status?: unknown } | null)?.status;
        const denied = status === 403 || status === 404;
        return (
            <Screen
                testID="conversation-details-placeholder"
                title={translate("conversation.rightTabDetails")}
                onBack={onBack}
                backLabel={translate("conversation.backToConversation")}
            >
                <View testID="conversation-details-error">
                    <EmptyState
                        tone="error"
                        title={translate(
                            denied ? "inbox.deniedTitle" : "inbox.errorTitle",
                        )}
                        description={translate(
                            denied ? "inbox.deniedDescription" : "inbox.errorDescription",
                        )}
                        action={
                            denied ? (
                                <Button
                                    testID="details-error-back"
                                    variant="secondary"
                                    size="sm"
                                    onPress={onBack}
                                >
                                    {translate("conversation.backToConversation")}
                                </Button>
                            ) : (
                                <Button
                                    testID="details-error-retry"
                                    variant="secondary"
                                    size="sm"
                                    onPress={detail.reload}
                                >
                                    {translate("inbox.retry")}
                                </Button>
                            )
                        }
                        secondaryActions={
                            denied ? null : (
                                <Button
                                    testID="details-error-back"
                                    variant="subtle"
                                    size="sm"
                                    onPress={onBack}
                                >
                                    {translate("conversation.backToConversation")}
                                </Button>
                            )
                        }
                    />
                </View>
            </Screen>
        );
    }

    return (
        <Screen
            testID="conversation-details-placeholder"
            title={translate("conversation.rightTabDetails")}
            onBack={onBack}
            backLabel={translate("conversation.backToConversation")}
        >
            <Surface testID="details-ask-bot" tone="card" rounded="card" padding="none">
                <AskBotButton
                    orgId={orgId}
                    conversation={conversation}
                    variant="row"
                />
            </Surface>
            <DetailsControlSection
                orgId={orgId}
                conversation={conversation}
                owner={ownerInfo}
                closed={closed}
                abilities={abilities}
                personal={personal}
                actorId={actorId}
                actorName={actorName}
                memberOwner={memberOwner}
                departments={departments}
                members={members}
                busyAction={busyAction}
                actionError={actionError}
                onTransfer={transferDepartment}
                onAssign={assignResponsible}
                onClose={closeCurrent}
                onReopen={reopenCurrent}
                onRefreshMembers={refreshMembers}
                onRefreshDepartments={refreshDepartments}
            />
            <DetailsContactSection
                conversation={conversation}
                channelLabel={channelLabel}
                viaNumber={viaNumber}
            />
            <DetailsContextSection
                orgId={orgId}
                conversationId={conversation.id}
                summary={conversation.summary}
                attachments={attachments}
            />
            <DetailsTechnicalSection
                conversationId={conversation.id}
                channel={conversation.channel}
                lastOutboxState={null}
                lastEventId={lastEventId}
            />
        </Screen>
    );
}
