import { useCallback, useState } from "react";
import { Pressable, View } from "react-native";
import type { Department } from "@console/api/structure";
import type { InboxConversation } from "@console/api/inbox";
import type { ConversationAbilities } from "@console/components/inbox/conversationData";
import { useI18n } from "../../i18n";
import { IconChevronDown } from "../../icons";
import { radii, sizes, spacing, useTheme } from "../../theme";
import { AppText, Button, ListRow, Sheet, Surface } from "../../ui";
import { DetailsOwnerCard } from "./DetailsOwnerCard";
import {
    assigneeOptions,
    sameActor,
    selectedAssigneeLabel,
    type MemberLineOwner,
    type OwnerCardInfo,
} from "./detailsData";

export type DetailsControlSectionProps = {
    orgId: string;
    conversation: InboxConversation;
    owner: OwnerCardInfo;
    closed: boolean;
    abilities: ConversationAbilities;
    actorId: string | null;
    actorName: string;
    memberOwner: MemberLineOwner | null;
    departments: Department[];
    members: string[];
    busyAction: string | null;
    actionError: string | null;
    onTransfer: (departmentId: string | null) => Promise<boolean>;
    onAssign: (actorId: string | null) => Promise<boolean>;
    onClose: () => Promise<boolean>;
    onReopen: () => Promise<boolean>;
    onRefreshMembers: () => void;
    onRefreshDepartments: () => void;
};

type ActiveSheet = "transfer" | "assign" | "close" | "reopen" | null;

function FieldRow({
    label,
    value,
    disabled,
    onPress,
    testID,
    valueTestID,
}: {
    label: string;
    value: string;
    disabled: boolean;
    onPress: () => void;
    testID: string;
    valueTestID: string;
}) {
    const { tokens } = useTheme();
    return (
        <Pressable
            testID={testID}
            accessibilityRole="button"
            accessibilityLabel={label}
            accessibilityValue={{ text: value }}
            accessibilityState={{ disabled }}
            disabled={disabled}
            onPress={onPress}
            style={{
                minHeight: sizes.minTapTarget,
                flexDirection: "row",
                alignItems: "center",
                justifyContent: "space-between",
                gap: spacing.md,
                paddingVertical: spacing.sm,
                paddingHorizontal: spacing.md,
                borderRadius: radii.item,
                backgroundColor: tokens.popSurfaceRaised,
                opacity: disabled ? 0.4 : 1,
            }}
        >
            <View style={{ flex: 1, minWidth: 0, gap: spacing.micro }}>
                <AppText variant="bodySm" tone="muted">
                    {label}
                </AppText>
                <AppText
                    testID={valueTestID}
                    variant="bodyMd"
                    tone="primary"
                    numberOfLines={1}
                >
                    {value}
                </AppText>
            </View>
            <IconChevronDown size={16} color={tokens.popTextMuted} />
        </Pressable>
    );
}

export function DetailsControlSection({
    orgId,
    conversation,
    owner,
    closed,
    abilities,
    actorId,
    actorName,
    memberOwner,
    departments,
    members,
    busyAction,
    actionError,
    onTransfer,
    onAssign,
    onClose,
    onReopen,
    onRefreshMembers,
    onRefreshDepartments,
}: DetailsControlSectionProps) {
    const { translate: t } = useI18n();
    const [sheet, setSheet] = useState<ActiveSheet>(null);
    const busy = busyAction !== null;
    const assignee = conversation.assignee_id ?? "";
    const currentDepartment = conversation.target_department_id ?? "";
    const departmentName =
        departments.find((department) => department.id === currentDepartment)?.name ?? "";
    const options = assigneeOptions({ actorId, assignee, memberOwner, members, translate: t });
    const assigneeValue = selectedAssigneeLabel({
        assignee,
        options,
        memberOwner,
        translate: t,
    });
    const canTransfer = !closed;
    const transferDisabled = busy || !abilities.canTakeover;
    const assignDisabled = busy || !(abilities.canAssignSelf || abilities.canAssignOthers);
    const showAssign = !closed;
    const canClose = !closed && abilities.canClose;
    const canReopen = closed && abilities.canReopen;
    const canCloseSheet = busyAction === null;

    const openTransfer = useCallback(() => {
        if (transferDisabled) return;
        onRefreshDepartments();
        onRefreshMembers();
        setSheet("transfer");
    }, [onRefreshDepartments, onRefreshMembers, transferDisabled]);

    const openAssign = useCallback(() => {
        if (assignDisabled) return;
        onRefreshMembers();
        setSheet("assign");
    }, [assignDisabled, onRefreshMembers]);

    const chooseTransfer = useCallback(
        (next: string) => {
            if (busy) return;
            setSheet(null);
            if (next === currentDepartment) return;
            void onTransfer(next === "" ? null : next);
        },
        [busy, currentDepartment, onTransfer],
    );

    const chooseAssign = useCallback(
        (next: string) => {
            if (busy) return;
            setSheet(null);
            if (next === "") {
                if (assignee === "") return;
                void onAssign(null);
                return;
            }
            if (assignee !== "" && sameActor(next, assignee)) return;
            void onAssign(next);
        },
        [assignee, busy, onAssign],
    );

    const closeSheet = useCallback(() => {
        if (!canCloseSheet) return;
        setSheet(null);
    }, [canCloseSheet]);

    const confirmClose = useCallback(() => {
        if (busy) return;
        void onClose().then((ok) => {
            if (ok) setSheet(null);
        });
    }, [busy, onClose]);

    const confirmReopen = useCallback(() => {
        if (busy) return;
        void onReopen().then((ok) => {
            if (ok) setSheet(null);
        });
    }, [busy, onReopen]);

    return (
        <View testID="details-section-control" style={{ gap: spacing.lg }}>
            <AppText variant="labelCaps" tone="muted" accessibilityRole="header">
                {t("conversation.sectionControl")}
            </AppText>
            {actionError !== null && sheet !== "close" && sheet !== "reopen" ? (
                <Surface tone="danger" rounded="card" padding="lg">
                    <AppText testID="details-action-error" role="alert" variant="bodySm" tone="danger">
                        {actionError}
                    </AppText>
                </Surface>
            ) : null}
            <Surface tone="card" rounded="card" padding="lg" style={{ gap: spacing.lg }}>
                <DetailsOwnerCard orgId={orgId} owner={owner} />
                {canTransfer ? (
                    <View style={{ gap: spacing.md }}>
                        <AppText variant="labelMd" tone="secondary">
                            {t("conversation.transferTitle")}
                        </AppText>
                        <FieldRow
                            testID="details-transfer-button"
                            valueTestID="details-transfer-value"
                            label={t("inbox.filterDepartment")}
                            value={
                                departmentName === ""
                                    ? t("conversation.departmentNone")
                                    : departmentName
                            }
                            disabled={transferDisabled}
                            onPress={openTransfer}
                        />
                        {showAssign ? (
                            <FieldRow
                                testID="details-assign-button"
                                valueTestID="details-assign-value"
                                label={t("conversation.assignResponsible")}
                                value={assigneeValue}
                                disabled={assignDisabled}
                                onPress={openAssign}
                            />
                        ) : null}
                    </View>
                ) : null}
                {canClose || canReopen ? (
                    <View style={{ flexDirection: "row" }}>
                        {canReopen ? (
                            <Button
                                testID="details-reopen-button"
                                variant="secondary"
                                size="sm"
                                disabled={busy}
                                onPress={() => {
                                    if (!busy) setSheet("reopen");
                                }}
                            >
                                {t("conversation.panelReopen")}
                            </Button>
                        ) : (
                            <Button
                                testID="details-close-button"
                                variant="subtle"
                                size="sm"
                                disabled={busy}
                                onPress={() => {
                                    if (!busy) setSheet("close");
                                }}
                            >
                                {t("conversation.panelClose")}
                            </Button>
                        )}
                    </View>
                ) : null}
            </Surface>
            <Sheet
                visible={sheet === "transfer"}
                onClose={closeSheet}
                title={t("conversation.transferTitle")}
                closeLabel={t("conversation.closeDialog")}
                testID="details-transfer-sheet"
            >
                <View style={{ gap: spacing.xs }}>
                    <ListRow
                        testID="details-transfer-option-none"
                        title={t("conversation.departmentNone")}
                        selected={currentDepartment === ""}
                        showDivider={departments.length > 0}
                        disabled={busy}
                        onPress={() => chooseTransfer("")}
                    />
                    {departments.map((department, index) => (
                        <ListRow
                            key={department.id}
                            testID={`details-transfer-option-${department.id}`}
                            title={department.name}
                            selected={currentDepartment === department.id}
                            showDivider={index < departments.length - 1}
                            disabled={busy}
                            onPress={() => chooseTransfer(department.id)}
                        />
                    ))}
                </View>
            </Sheet>
            <Sheet
                visible={sheet === "assign"}
                onClose={closeSheet}
                title={t("conversation.assignTitle")}
                description={t("conversation.assignDescription")}
                closeLabel={t("conversation.closeDialog")}
                testID="details-assign-sheet"
            >
                <View style={{ gap: spacing.xs }}>
                    <ListRow
                        testID="details-assign-option-none"
                        title={t("conversation.assignNone")}
                        selected={assignee === ""}
                        showDivider={options.length > 0}
                        disabled={busy}
                        onPress={() => chooseAssign("")}
                    />
                    {options.map((option, index) => (
                        <ListRow
                            key={option.value}
                            testID={`details-assign-option-${option.value}`}
                            title={option.label}
                            selected={assignee !== "" && sameActor(option.value, assignee)}
                            showDivider={index < options.length - 1}
                            disabled={busy}
                            onPress={() => chooseAssign(option.value)}
                        />
                    ))}
                </View>
            </Sheet>
            <Sheet
                visible={sheet === "close"}
                onClose={closeSheet}
                title={t("conversation.closeConfirmTitle")}
                description={t("conversation.closeConfirmBody")}
                closeLabel={t("conversation.closeDialog")}
                testID="details-close-sheet"
                footer={
                    <>
                        <Button
                            testID="details-close-cancel"
                            variant="secondary"
                            size="sm"
                            disabled={busyAction === "close"}
                            onPress={() => setSheet(null)}
                        >
                            {t("conversation.cancelAction")}
                        </Button>
                        <Button
                            testID="details-close-confirm"
                            variant="danger"
                            size="sm"
                            loading={busyAction === "close"}
                            disabled={busy && busyAction !== "close"}
                            onPress={confirmClose}
                        >
                            {t("conversation.close")}
                        </Button>
                    </>
                }
            >
                {actionError === null ? null : (
                    <AppText testID="details-close-error" role="alert" variant="bodySm" tone="danger">
                        {actionError}
                    </AppText>
                )}
            </Sheet>
            <Sheet
                visible={sheet === "reopen"}
                onClose={closeSheet}
                title={t("conversation.panelReopen")}
                description={t("details.reopenConfirmBody")}
                closeLabel={t("conversation.closeDialog")}
                testID="details-reopen-sheet"
                footer={
                    <>
                        <Button
                            testID="details-reopen-cancel"
                            variant="secondary"
                            size="sm"
                            disabled={busyAction === "reopen"}
                            onPress={() => setSheet(null)}
                        >
                            {t("conversation.cancelAction")}
                        </Button>
                        <Button
                            testID="details-reopen-confirm"
                            variant="primary"
                            size="sm"
                            loading={busyAction === "reopen"}
                            disabled={busy && busyAction !== "reopen"}
                            onPress={confirmReopen}
                        >
                            {t("conversation.reopen")}
                        </Button>
                    </>
                }
            >
                {actionError === null ? null : (
                    <AppText testID="details-reopen-error" role="alert" variant="bodySm" tone="danger">
                        {actionError}
                    </AppText>
                )}
            </Sheet>
        </View>
    );
}
