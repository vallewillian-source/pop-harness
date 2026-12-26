import { View } from "react-native";
import type { InternalMessage } from "@console/api/internalChat";
import {
    actorLabel,
    type InternalNames,
    type InternalSystemEvent,
} from "@console/components/internal/internalData";
import { useI18n } from "../../../i18n";
import { spacing, useTheme } from "../../../theme";
import { AppText, Skeleton } from "../../../ui";
import type { JumpNoticeState } from "../../conversation/reply/useMessageJump";
import type { InternalOutgoingMessage } from "../InternalInboxProvider";
import { internalDate, internalTime } from "../list/stamp";

export type Entry =
    | { key: string; at: number; kind: "message"; message: InternalMessage }
    | { key: string; at: number; kind: "system"; system: InternalSystemEvent }
    | { key: string; at: number; kind: "outgoing"; outgoing: InternalOutgoingMessage };

export type RenderRow =
    | { kind: "day"; key: string; at: number }
    | { kind: "unread"; key: string; count: number }
    | { kind: "system"; key: string; system: InternalSystemEvent }
    | { kind: "outgoing"; key: string; outgoing: InternalOutgoingMessage }
    | { kind: "message"; key: string; message: InternalMessage };

export function entriesOf(
    messages: readonly InternalMessage[],
    systemEvents: readonly InternalSystemEvent[],
    outgoing: readonly InternalOutgoingMessage[],
): Entry[] {
    const entries: Entry[] = messages.map((message) => ({
        key: `message:${message.id}`,
        at: message.created_at,
        kind: "message",
        message,
    }));
    for (const system of systemEvents) {
        entries.push({ key: `system:${system.key}`, at: system.at, kind: "system", system });
    }
    for (const item of outgoing) {
        entries.push({
            key: `outgoing:${item.key}`,
            at: item.createdAt,
            kind: "outgoing",
            outgoing: item,
        });
    }
    return entries.sort((left, right) => {
        if (left.at !== right.at) return left.at - right.at;
        return left.key < right.key ? -1 : left.key > right.key ? 1 : 0;
    });
}

export function dividerMessageId(
    messages: readonly InternalMessage[],
    unread: number,
    selfId: string | null,
): string | undefined {
    if (unread <= 0) return undefined;
    let seen = 0;
    for (let index = messages.length - 1; index >= 0; index -= 1) {
        const message = messages[index];
        if (message === undefined) continue;
        if (selfId !== null && message.author_id === selfId) continue;
        seen += 1;
        if (seen >= unread) return message.id;
    }
    return undefined;
}

export function buildRenderRows(
    entries: readonly Entry[],
    dividerId: string | undefined,
    unread: number,
): RenderRow[] {
    const built: RenderRow[] = [];
    let previousDay = "";
    for (const entry of entries) {
        const day = new Date(entry.at).toDateString();
        if (day !== previousDay) {
            previousDay = day;
            built.push({ kind: "day", key: `day:${entry.key}`, at: entry.at });
        }
        if (entry.kind === "system") {
            built.push({ kind: "system", key: entry.key, system: entry.system });
            continue;
        }
        if (entry.kind === "outgoing") {
            built.push({ kind: "outgoing", key: entry.key, outgoing: entry.outgoing });
            continue;
        }
        if (entry.message.id === dividerId) {
            built.push({
                kind: "unread",
                key: `unread:${entry.key}`,
                count: unread,
            });
        }
        built.push({ kind: "message", key: entry.key, message: entry.message });
    }
    return built.reverse();
}

function systemText(
    system: InternalSystemEvent,
    names: InternalNames,
    translate: ReturnType<typeof useI18n>["translate"],
): string {
    const actor = actorLabel(system.actorId, names);
    const member = actorLabel(system.memberId, names);
    if (system.kind === "added") {
        return translate("internal.systemAddedParticipant", { actor, member });
    }
    if (system.kind === "removed") {
        return translate("internal.systemRemovedParticipant", { actor, member });
    }
    return translate("internal.systemLeftGroup", { member });
}

export function noticeTextKey(state: JumpNoticeState): string {
    if (state === "otherConversation") return "conversation.reply.otherConversation";
    if (state === "otherChat") return "conversation.reply.otherChat";
    return "conversation.reply.missing";
}

export function DayRow({ at, locale }: { at: number; locale: string }) {
    const { tokens } = useTheme();
    return (
        <View
            style={{
                width: "100%",
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
            }}
        >
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
            <AppText variant="labelCaps" tone="muted">
                {internalDate(at, locale)}
            </AppText>
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
        </View>
    );
}

export function UnreadRow({ count }: { count: number }) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            testID="internal-unread-divider"
            style={{
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.md,
            }}
        >
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
            <AppText variant="labelCaps" tone="muted">
                {translate("internal.unreadDivider", { count })}
            </AppText>
            <View style={{ flex: 1, height: 1, backgroundColor: tokens.popLine }} />
        </View>
    );
}

export function SystemRow({
    system,
    names,
    locale,
}: {
    system: InternalSystemEvent;
    names: InternalNames;
    locale: string;
}) {
    const { translate } = useI18n();
    return (
        <View style={{ alignItems: "center", gap: 2 }}>
            <AppText variant="bodySm" tone="muted" align="center">
                {systemText(system, names, translate)}
            </AppText>
            <AppText
                variant="monoBody"
                tone="muted"
                style={{ fontSize: 10, lineHeight: 12 }}
            >
                {internalTime(system.at, locale)}
            </AppText>
        </View>
    );
}

export function ThreadSkeleton() {
    const { translate } = useI18n();
    return (
        <View
            testID="internal-thread-skeleton"
            accessibilityLabel={translate("internal.loadingConversation")}
            style={{ gap: spacing.lg, paddingTop: spacing.md }}
        >
            <Skeleton width="62%" height={48} radius="button" />
            <Skeleton width="52%" height={40} radius="button" style={{ alignSelf: "flex-end" }} />
            <Skeleton width="70%" height={56} radius="button" />
            <Skeleton width="46%" height={44} radius="button" style={{ alignSelf: "flex-end" }} />
        </View>
    );
}
