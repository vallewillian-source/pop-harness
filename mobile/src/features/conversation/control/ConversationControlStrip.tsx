import { useEffect, useRef, useState } from "react";
import {
    ActivityIndicator,
    Pressable,
    View,
    useWindowDimensions,
} from "react-native";
import { useAgentAvatarSource } from "@console/api/agentAvatars";
import { useI18n } from "../../../i18n";
import { radii, sizes, spacing, useTheme, type ThemeTokens } from "../../../theme";
import { agentRingColor } from "../../../theme/agentRing";
import { AppText, Avatar, Button, Sheet, Surface, Tag, type TagTone } from "../../../ui";
import { useKeyboardCompact } from "../../../ui/useKeyboardOpen";
import { ConversationControlSheet } from "./ConversationControlSheet";
import type { ConversationControl, ConversationOwner } from "./useConversationControl";

export const CONTROL_STRIP_HEIGHT = 36;
export const CONTROL_STRIP_MAX_HEIGHT = 52;

export function controlStripHeight(fontScale: number): number {
    const scale = Number.isFinite(fontScale) && fontScale > 0 ? fontScale : 1;
    return Math.min(
        CONTROL_STRIP_MAX_HEIGHT,
        Math.max(CONTROL_STRIP_HEIGHT, Math.round(CONTROL_STRIP_HEIGHT * scale)),
    );
}

export type ConversationControlStripModel = Pick<
    ConversationControl,
    | "orgId"
    | "owner"
    | "agentName"
    | "actorName"
    | "departmentName"
    | "memberLabel"
    | "abilities"
    | "agentId"
    | "agentAvatarVersion"
    | "agentAvatarBorderColor"
    | "busy"
    | "actionError"
    | "handbackOpen"
    | "handbackBusy"
    | "takeover"
    | "requestHandback"
    | "closeHandback"
    | "confirmHandback"
>;

export type ConversationControlStripProps = {
    control: ConversationControlStripModel;
    testID?: string;
};

type StripAction = "takeover" | "handback" | null;

type StripVisual = {
    dot: string;
    tagTone: TagTone;
    avatarName: string;
    showAvatar: boolean;
    badge: string;
    modalTitle: string;
    stripTitle: string;
    body: string;
    action: StripAction;
    actionLabel: string | null;
};

function dotColor(tone: "success" | "info" | "attention" | "muted", tokens: ThemeTokens): string {
    switch (tone) {
        case "success":
            return tokens.popSuccess;
        case "info":
            return tokens.popInfoStrong;
        case "attention":
            return tokens.popAccent;
        case "muted":
            return tokens.popTextMuted;
    }
}

function tagTone(tone: "success" | "info" | "attention" | "muted"): TagTone {
    switch (tone) {
        case "success":
            return "success";
        case "info":
            return "info";
        case "attention":
            return "accent";
        case "muted":
            return "neutral";
    }
}

export function ConversationControlStrip({
    control,
    testID = "conversation-control-strip",
}: ConversationControlStripProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const { fontScale } = useWindowDimensions();
    const compactKeyboard = useKeyboardCompact();
    const [sheetOpen, setSheetOpen] = useState(false);
    const wasBusy = useRef(false);
    const noAssistant = control.agentId === null;
    const agentOwner = control.owner === "ai" || control.owner === "queue";
    const showAgentPhoto = agentOwner && !noAssistant;
    const agentAvatarUrl = useAgentAvatarSource(
        control.orgId,
        showAgentPhoto ? (control.agentId ?? "") : "",
        showAgentPhoto ? control.agentAvatarVersion : null,
    );
    const ringColor = agentOwner
        ? agentRingColor(tokens, control.agentAvatarBorderColor)
        : control.owner === "human"
          ? tokens.popIdentityMembers
          : undefined;
    const noAssistantLabel = control.memberLabel ?? translate("inbox.noAssistant");
    const agent = noAssistant
        ? noAssistantLabel
        : control.agentName.trim() === ""
          ? translate("inbox.ownerAiTag")
          : control.agentName.trim();
    const actor =
        control.actorName.trim() === ""
            ? translate("conversation.stripHumanTitle")
            : control.actorName.trim();
    const department =
        control.departmentName.trim() === ""
            ? translate("inbox.allDepartments")
            : control.departmentName.trim();

    const visuals: Record<ConversationOwner, StripVisual> = {
        human: {
            dot: dotColor("success", tokens),
            tagTone: tagTone("success"),
            avatarName: actor,
            showAvatar: true,
            badge: translate("conversation.stripHumanBadge"),
            modalTitle:
                control.memberLabel !== null
                    ? noAssistantLabel
                    : translate("conversation.stripHumanTitle"),
            stripTitle:
                control.memberLabel !== null
                    ? noAssistantLabel
                    : translate("conversation.stripHumanTitle"),
            body:
                control.memberLabel !== null
                    ? ""
                    : noAssistant
                      ? noAssistantLabel
                      : translate("conversation.stripHumanBody", { agent }),
            action:
                control.abilities.canHandback && !noAssistant && control.memberLabel === null
                    ? "handback"
                    : null,
            actionLabel:
                control.abilities.canHandback && !noAssistant && control.memberLabel === null
                    ? translate("conversation.stripHumanAction")
                    : null,
        },
        ai: {
            dot: dotColor("info", tokens),
            tagTone: tagTone("info"),
            avatarName: agent,
            showAvatar: !noAssistant,
            badge: noAssistant
                ? translate("inbox.ownerUnassigned")
                : translate("conversation.stripAiBadge"),
            modalTitle: noAssistant
                ? noAssistantLabel
                : translate("conversation.stripAiTitle", { agent }),
            stripTitle: noAssistant
                ? noAssistantLabel
                : translate("conversation.stripAiTitle", { agent }),
            body: noAssistant ? "" : translate("conversation.stripAiBody"),
            action: control.abilities.canTakeover ? "takeover" : null,
            actionLabel: control.abilities.canTakeover
                ? translate("conversation.stripAiAction")
                : null,
        },
        queue: {
            dot: dotColor("attention", tokens),
            tagTone: tagTone("attention"),
            avatarName: agent,
            showAvatar: !noAssistant,
            badge: translate("conversation.stripQueuedBadge"),
            modalTitle: noAssistant
                ? noAssistantLabel
                : translate("conversation.stripQueuedTitle"),
            stripTitle: noAssistant
                ? noAssistantLabel
                : translate("conversation.stripQueuedTitle"),
            body: noAssistant
                ? `${noAssistantLabel} · ${department}`
                : translate("conversation.stripQueuedBody", { agent, department }),
            action: control.abilities.canTakeover ? "takeover" : null,
            actionLabel: control.abilities.canTakeover
                ? translate("conversation.stripQueuedAction")
                : null,
        },
        closed: {
            dot: dotColor("muted", tokens),
            tagTone: tagTone("muted"),
            avatarName: actor,
            showAvatar: false,
            badge: translate("inbox.ownerClosedTag"),
            modalTitle: translate("conversation.stripClosedTitle"),
            stripTitle: translate("conversation.conversationClosed"),
            body: "",
            action: null,
            actionLabel: null,
        },
    };

    const visual = visuals[control.owner];
    const height = controlStripHeight(fontScale);
    const actionHeight = Math.max(sizes.minTapTarget, height + 8);
    const actionTestID =
        visual.action === "handback"
            ? "conversation-control-handback"
            : visual.action === "takeover"
              ? "conversation-control-takeover"
              : undefined;

    useEffect(() => {
        if (wasBusy.current && !control.busy && control.actionError === null && sheetOpen) {
            setSheetOpen(false);
        }
        wasBusy.current = control.busy;
    }, [control.busy, control.actionError, sheetOpen]);

    const pressSheetAction = () => {
        if (control.busy) return;
        if (visual.action === "handback") {
            setSheetOpen(false);
            control.requestHandback();
            return;
        }
        if (visual.action === "takeover") {
            control.takeover();
        }
    };

    return (
        <>
            {compactKeyboard ? null : (
                <Surface
                    testID={testID}
                    tone="card"
                    rounded="none"
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        height,
                        paddingHorizontal: spacing.xl,
                        gap: spacing.sm,
                    }}
                >
                    <Pressable
                        testID="conversation-control-open"
                        accessibilityRole="button"
                        accessibilityLabel={translate("conversation.controlStripLabel")}
                        onPress={() => setSheetOpen(true)}
                        style={{
                            flex: 1,
                            minWidth: 0,
                            height: actionHeight,
                            marginVertical: -4,
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.md,
                        }}
                    >
                        <View
                            testID="conversation-control-dot"
                            style={{
                                width: 8,
                                height: 8,
                                borderRadius: radii.full,
                                backgroundColor: visual.dot,
                                flexShrink: 0,
                            }}
                        />
                        {control.actionError === null ? (
                            <AppText
                                testID="conversation-control-title"
                                variant="bodySm"
                                tone="primary"
                                numberOfLines={1}
                                style={{ flex: 1, minWidth: 0 }}
                            >
                                {visual.stripTitle}
                            </AppText>
                        ) : (
                            <AppText
                                testID="conversation-control-error"
                                variant="bodySm"
                                tone="danger"
                                numberOfLines={1}
                                role="alert"
                                style={{ flex: 1, minWidth: 0 }}
                            >
                                {control.actionError}
                            </AppText>
                        )}
                    </Pressable>
                    {visual.action === null || visual.actionLabel === null ? null : (
                        <Pressable
                            testID={actionTestID}
                            accessibilityRole="button"
                            accessibilityLabel={visual.actionLabel}
                            accessibilityState={{ disabled: control.busy, busy: control.busy }}
                            disabled={control.busy}
                            onPress={() => {
                                if (control.busy) return;
                                if (visual.action === "handback") {
                                    control.requestHandback();
                                    return;
                                }
                                control.takeover();
                            }}
                            style={{
                                minWidth: sizes.minTapTarget,
                                height: actionHeight,
                                marginVertical: -4,
                                justifyContent: "center",
                                alignItems: "center",
                                paddingHorizontal: spacing.xs,
                                opacity: control.busy ? 0.6 : 1,
                            }}
                        >
                            {control.busy ? (
                                <ActivityIndicator
                                    testID={
                                        actionTestID === undefined
                                            ? undefined
                                            : `${actionTestID}-spinner`
                                    }
                                    size="small"
                                    color={tokens.pophAccentInk}
                                />
                            ) : (
                                <AppText
                                    variant="labelMd"
                                    tone="accentInk"
                                    numberOfLines={1}
                                >
                                    {visual.actionLabel}
                                </AppText>
                            )}
                        </Pressable>
                    )}
                </Surface>
            )}
            <ConversationControlSheet
                visible={sheetOpen}
                onClose={() => setSheetOpen(false)}
                sheetTitle={translate("conversation.controlStripLabel")}
                closeLabel={translate("conversation.closeDialog")}
                badge={visual.badge}
                badgeTone={visual.tagTone}
                title={visual.modalTitle}
                body={visual.body}
                error={control.actionError}
                showAvatar={visual.showAvatar}
                avatarName={visual.avatarName}
                avatarImageSource={
                    showAgentPhoto && agentAvatarUrl !== null
                        ? { uri: agentAvatarUrl }
                        : null
                }
                ringColor={ringColor}
                actionLabel={visual.actionLabel}
                actionVariant={visual.action === "handback" ? "secondary" : "primary"}
                onAction={
                    visual.action === null || visual.actionLabel === null
                        ? undefined
                        : pressSheetAction
                }
                busy={control.busy}
            />
            <Sheet
                visible={control.handbackOpen}
                onClose={control.closeHandback}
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
                            disabled={control.handbackBusy}
                            onPress={control.closeHandback}
                        >
                            {translate("conversation.cancelAction")}
                        </Button>
                        <Button
                            testID="conversation-handback-confirm"
                            variant="primary"
                            size="sm"
                            loading={control.handbackBusy}
                            disabled={control.handbackBusy}
                            onPress={control.confirmHandback}
                        >
                            {translate("conversation.handback")}
                        </Button>
                    </>
                }
            >
                {control.actionError === null ? null : (
                    <View role="alert" accessibilityLiveRegion="assertive">
                        <AppText
                            testID="conversation-handback-error"
                            variant="bodySm"
                            tone="danger"
                        >
                            {control.actionError}
                        </AppText>
                    </View>
                )}
            </Sheet>
        </>
    );
}
