import { View, type StyleProp, type ViewStyle } from "react-native";
import type { ReactionGroup } from "@console/api/conversation";
import { ownReaction, reactionTotal } from "@console/components/inbox/conversationData";
import { useI18n } from "../../../i18n";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText } from "../../../ui";

export type ReactionPillProps = {
    groups: ReactionGroup[];
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function ReactionPill({ groups, testID, style }: ReactionPillProps) {
    const { translate } = useI18n();
    const { tokens, fontFamilies } = useTheme();
    if (groups.length === 0) return null;
    const total = reactionTotal(groups);
    const own = ownReaction(groups);
    const visible = groups.slice(0, 3);
    const hiddenKinds = groups.length - visible.length;
    const detail = groups
        .map((group) =>
            translate("conversation.reactions.pillDetail", {
                emoji: group.emoji,
                count: group.count,
            }),
        )
        .join(", ");
    const label = translate("conversation.reactions.pillLabel", { count: total, detail });

    return (
        <View
            testID={testID}
            accessibilityLabel={label}
            style={[
                {
                    flexDirection: "row",
                    alignItems: "center",
                    flexWrap: "wrap",
                    gap: spacing.md,
                    alignSelf: "flex-start",
                    maxWidth: "100%",
                    minHeight: 32,
                    paddingHorizontal: spacing.lg,
                    paddingVertical: spacing.xs,
                    borderWidth: 1,
                    borderColor: tokens.popLine,
                    borderRadius: radii.control,
                    backgroundColor: tokens.popSurfaceRaised,
                },
                style,
            ]}
        >
            {visible.map((group) => {
                const isOwn =
                    own !== null && group.reactors.some((reactor) => reactor.kind === "account");
                return (
                    <AppText
                        key={group.emoji}
                        variant="monoBody"
                        tone="primary"
                        style={{
                            fontSize: 12,
                            lineHeight: 16,
                            fontFamily: isOwn ? fontFamilies.sansBold : fontFamilies.monoRegular,
                            fontWeight: isOwn ? "700" : "400",
                        }}
                    >
                        {group.emoji} {group.count}
                    </AppText>
                );
            })}
            {hiddenKinds > 0 ? (
                <AppText
                    variant="monoBody"
                    tone="secondary"
                    style={{ fontSize: 12, lineHeight: 16 }}
                >
                    {translate("conversation.reactions.moreCount", { count: hiddenKinds })}
                </AppText>
            ) : null}
            {groups.length > 1 ? (
                <AppText
                    variant="monoBody"
                    tone="secondary"
                    style={{ fontSize: 12, lineHeight: 16 }}
                >
                    {translate("conversation.reactions.total", { count: total })}
                </AppText>
            ) : null}
        </View>
    );
}
