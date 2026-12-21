import { useEffect, useMemo, useState } from "react";
import { View } from "react-native";
import { INTERNAL_ROLE_CREATOR } from "@console/api/internalChat";
import {
    actorLabel,
    isGroup,
    participantLabel,
} from "@console/components/internal/internalData";
import { useI18n } from "../../../i18n";
import { IconLogOut } from "../../../icons";
import { spacing } from "../../../theme";
import {
    AppText,
    Avatar,
    Button,
    ListRow,
    Sheet,
    Surface,
    Tag,
} from "../../../ui";
import { useInternalInbox } from "../InternalInboxProvider";
import { groupMembersByDepartment } from "../new/memberGroups";

export function InternalParticipantsSheet() {
    const { translate } = useI18n();
    const inbox = useInternalInbox();
    const conversation = inbox.selected;
    const conversationId = conversation?.id ?? null;
    const [confirmLeave, setConfirmLeave] = useState(false);
    const [removeTarget, setRemoveTarget] = useState<string | null>(null);

    useEffect(() => {
        setConfirmLeave(false);
        setRemoveTarget(null);
    }, [inbox.drawerOpen, conversationId]);

    const groups = useMemo(
        () =>
            groupMembersByDepartment(
                inbox.candidates,
                inbox.memberDepartments,
                inbox.departmentNames,
            ),
        [inbox.candidates, inbox.memberDepartments, inbox.departmentNames],
    );

    if (conversation === null) return null;

    const open = inbox.drawerOpen;
    const group = isGroup(conversation);
    const title = inbox.conversationTitleOf(conversation);
    const count =
        conversation.participants.length === 1
            ? translate("internal.participantsCountOne", {
                  count: conversation.participants.length,
              })
            : translate("internal.participantsCountMany", {
                  count: conversation.participants.length,
              });
    const canRemove =
        group &&
        inbox.canWrite &&
        (inbox.manager || conversation.created_by === inbox.selfId);
    const confirming = confirmLeave || removeTarget !== null;
    const removeLabel = removeTarget === null ? "" : actorLabel(removeTarget, inbox.names);

    const close = () => {
        setConfirmLeave(false);
        setRemoveTarget(null);
        inbox.setDrawerOpen(false);
    };

    const descriptionFor = (participant: (typeof conversation.participants)[number]) => {
        const role = participant.role === INTERNAL_ROLE_CREATOR ? translate("internal.creatorTag") : "";
        const departmentId = inbox.memberDepartments[participant.actor_id];
        const department =
            departmentId === undefined ? "" : (inbox.departmentNames[departmentId] ?? "");
        return [role, department].filter((value) => value !== "").join(" · ");
    };

    const footer =
        group && inbox.canWrite && !confirming ? (
            <Button
                testID="internal-participants-leave"
                variant="danger"
                size="md"
                icon={<IconLogOut size={14} />}
                disabled={inbox.participantsBusy}
                onPress={() => setConfirmLeave(true)}
            >
                {translate("internal.leave")}
            </Button>
        ) : undefined;

    return (
        <Sheet
            visible={open}
            onClose={close}
            title={translate("internal.participantsDrawerTitle")}
            description={`${title} · ${count}`}
            closeLabel={translate("internal.closeDialog")}
            footer={footer}
            testID="internal-participants-sheet"
        >
            {confirmLeave ? (
                <Surface
                    testID="internal-leave-confirm"
                    tone="danger"
                    rounded="card"
                    padding="lg"
                    bordered
                    style={{ gap: spacing.md }}
                >
                    <AppText variant="titleMd" tone="primary">
                        {translate("internal.leaveConfirmTitle", { name: title })}
                    </AppText>
                    <AppText variant="bodyMd" tone="secondary">
                        {translate("internal.leaveConfirmBody")}
                    </AppText>
                    <View
                        style={{
                            flexDirection: "row",
                            flexWrap: "wrap",
                            justifyContent: "flex-end",
                            gap: spacing.md,
                        }}
                    >
                        <Button
                            testID="internal-leave-cancel"
                            variant="secondary"
                            size="sm"
                            disabled={inbox.participantsBusy}
                            onPress={() => setConfirmLeave(false)}
                        >
                            {translate("internal.cancel")}
                        </Button>
                        <Button
                            testID="internal-leave-confirm-button"
                            variant="danger"
                            size="sm"
                            loading={inbox.participantsBusy}
                            disabled={inbox.participantsBusy}
                            onPress={() => {
                                setConfirmLeave(false);
                                inbox.leave();
                            }}
                        >
                            {translate("internal.leave")}
                        </Button>
                    </View>
                </Surface>
            ) : removeTarget !== null ? (
                <Surface
                    testID="internal-remove-confirm"
                    tone="danger"
                    rounded="card"
                    padding="lg"
                    bordered
                    style={{ gap: spacing.md }}
                >
                    <AppText variant="titleMd" tone="primary">
                        {translate("internal.removeConfirmTitle", { name: removeLabel })}
                    </AppText>
                    <AppText variant="bodyMd" tone="secondary">
                        {translate("internal.removeConfirmBody", { name: removeLabel })}
                    </AppText>
                    <View
                        style={{
                            flexDirection: "row",
                            flexWrap: "wrap",
                            justifyContent: "flex-end",
                            gap: spacing.md,
                        }}
                    >
                        <Button
                            testID="internal-remove-cancel"
                            variant="secondary"
                            size="sm"
                            disabled={inbox.participantsBusy}
                            onPress={() => setRemoveTarget(null)}
                        >
                            {translate("internal.cancel")}
                        </Button>
                        <Button
                            testID="internal-remove-confirm-button"
                            variant="danger"
                            size="sm"
                            loading={inbox.participantsBusy}
                            disabled={inbox.participantsBusy}
                            onPress={() => {
                                const target = removeTarget;
                                setRemoveTarget(null);
                                inbox.removeParticipant(target);
                            }}
                        >
                            {translate("internal.removeParticipant")}
                        </Button>
                    </View>
                </Surface>
            ) : (
                <>
                    {inbox.canWrite ? (
                        <View testID="internal-participants-add" style={{ gap: spacing.sm }}>
                            <AppText variant="labelCaps" tone="secondary">
                                {translate("internal.addParticipantLabel")}
                            </AppText>
                            {inbox.candidates.length === 0 ? (
                                <AppText
                                    testID="internal-participants-add-empty"
                                    variant="bodySm"
                                    tone="muted"
                                >
                                    {translate("internal.addParticipantEmpty")}
                                </AppText>
                            ) : (
                                groups.map((memberGroup) => (
                                    <View
                                        key={memberGroup.departmentId ?? "none"}
                                        testID={
                                            memberGroup.departmentId === null
                                                ? "internal-participants-department-none"
                                                : `internal-participants-department-${memberGroup.departmentId}`
                                        }
                                        style={{ gap: spacing.xs }}
                                    >
                                        {memberGroup.departmentName === "" ? null : (
                                            <AppText
                                                testID={`internal-participants-department-name-${memberGroup.departmentId ?? "none"}`}
                                                variant="labelCaps"
                                                tone="muted"
                                            >
                                                {memberGroup.departmentName}
                                            </AppText>
                                        )}
                                        <Surface
                                            tone="card"
                                            rounded="card"
                                            padding="none"
                                            style={{ overflow: "hidden" }}
                                        >
                                            {memberGroup.actors.map((actorId, index) => {
                                                const label = actorLabel(actorId, inbox.names);
                                                return (
                                                    <ListRow
                                                        key={actorId}
                                                        testID={`internal-participant-candidate-${actorId}`}
                                                        title={label}
                                                        leading={<Avatar name={label} size={30} />}
                                                        showDivider={
                                                            index <
                                                            memberGroup.actors.length - 1
                                                        }
                                                        trailing={
                                                            <Button
                                                                testID={`internal-participant-add-${actorId}`}
                                                                variant="subtle"
                                                                size="sm"
                                                                loading={inbox.participantsBusy}
                                                                disabled={inbox.participantsBusy}
                                                                onPress={() =>
                                                                    inbox.addParticipant(actorId)
                                                                }
                                                            >
                                                                {translate(
                                                                    "internal.addParticipant",
                                                                )}
                                                            </Button>
                                                        }
                                                    />
                                                );
                                            })}
                                        </Surface>
                                    </View>
                                ))
                            )}
                        </View>
                    ) : null}

                    {inbox.participantsError === null ? null : (
                        <View role="alert" accessibilityLiveRegion="polite">
                            <AppText
                                testID="internal-participants-error"
                                variant="bodySm"
                                tone="danger"
                            >
                                {inbox.participantsError}
                            </AppText>
                        </View>
                    )}

                    <View testID="internal-participants-list" style={{ gap: spacing.sm }}>
                        <Surface
                            tone="card"
                            rounded="card"
                            padding="none"
                            style={{ overflow: "hidden" }}
                        >
                            {conversation.participants.map((participant, index) => {
                                const label = participantLabel(participant, inbox.names);
                                const self = participant.actor_id === inbox.selfId;
                                const removable = canRemove && !self;
                                const description = descriptionFor(participant);
                                return (
                                    <ListRow
                                        key={participant.actor_id}
                                        testID={`internal-participant-${participant.actor_id}`}
                                        title={label}
                                        description={
                                            description === "" ? undefined : description
                                        }
                                        leading={<Avatar name={label} size={34} />}
                                        showDivider={
                                            index < conversation.participants.length - 1
                                        }
                                        trailing={
                                            self ? (
                                                <Tag
                                                    testID={`internal-participant-you-${participant.actor_id}`}
                                                    tier="quiet"
                                                >
                                                    {translate("internal.youTag")}
                                                </Tag>
                                            ) : removable ? (
                                                <Button
                                                    testID={`internal-participant-remove-${participant.actor_id}`}
                                                    variant="subtle"
                                                    size="sm"
                                                    disabled={inbox.participantsBusy}
                                                    onPress={() =>
                                                        setRemoveTarget(participant.actor_id)
                                                    }
                                                >
                                                    {translate("internal.removeParticipant")}
                                                </Button>
                                            ) : undefined
                                        }
                                    />
                                );
                            })}
                        </Surface>
                    </View>
                </>
            )}
        </Sheet>
    );
}
