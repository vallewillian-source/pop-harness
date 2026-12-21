import { View } from "react-native";
import { useAgentAvatarSource } from "@console/api/agentAvatars";
import { IconCheck, IconClock } from "../../icons";
import { radii, spacing, useTheme, type ThemeTokens } from "../../theme";
import { AppText, Avatar } from "../../ui";
import type { OwnerCardInfo } from "./detailsData";

function agentRingColor(tokens: ThemeTokens, borderColor: string | null): string {
    const key = (borderColor ?? "").trim().toLowerCase();
    switch (key) {
        case "cyan":
            return tokens.pophAgentRingCyan;
        case "teal":
            return tokens.pophAgentRingTeal;
        case "emerald":
            return tokens.pophAgentRingEmerald;
        case "amber":
            return tokens.pophAgentRingAmber;
        case "orange":
            return tokens.pophAgentRingOrange;
        case "rose":
            return tokens.pophAgentRingRose;
        case "indigo":
            return tokens.pophAgentRingIndigo;
        case "blue":
            return tokens.pophAgentRingBlue;
        default:
            return tokens.pophAgentRingBlue;
    }
}

export type DetailsOwnerCardProps = {
    orgId: string;
    owner: OwnerCardInfo;
};

export function DetailsOwnerCard({ orgId, owner }: DetailsOwnerCardProps) {
    const { tokens } = useTheme();
    const agentId = owner.avatar?.identity === "agents" ? owner.avatar.agentId : "";
    const agentVersion =
        owner.avatar?.identity === "agents" ? owner.avatar.avatarVersion : null;
    const agentUrl = useAgentAvatarSource(orgId, agentId, agentVersion);
    const ringColor =
        owner.avatar === null
            ? undefined
            : owner.avatar.identity === "agents"
              ? agentRingColor(tokens, owner.avatar.borderColor)
              : tokens.popIdentityMembers;
    return (
        <View
            testID="details-owner-card"
            style={{
                flexDirection: "row",
                alignItems: "center",
                gap: spacing.lg,
                minHeight: 44,
            }}
        >
            {owner.avatar === null ? (
                <View
                    testID="details-owner-tone"
                    accessibilityElementsHidden
                    importantForAccessibility="no"
                    style={{
                        width: 32,
                        height: 32,
                        alignItems: "center",
                        justifyContent: "center",
                        borderRadius: radii.avatarSm,
                        backgroundColor: tokens.popSurfaceRaised,
                    }}
                >
                    {owner.tone === "queue" ? (
                        <IconClock size={16} color={tokens.popTextSecondary} />
                    ) : (
                        <IconCheck size={16} color={tokens.popTextSecondary} />
                    )}
                </View>
            ) : (
                <Avatar
                    testID="details-owner-avatar"
                    name={owner.avatar.name}
                    size={32}
                    ringColor={ringColor}
                    imageSource={
                        owner.avatar.identity === "agents" && agentUrl !== null
                            ? { uri: agentUrl }
                            : null
                    }
                />
            )}
            <View style={{ flex: 1, minWidth: 0, gap: spacing.micro }}>
                <AppText
                    testID="details-owner-title"
                    variant="labelMd"
                    tone="primary"
                    numberOfLines={1}
                >
                    {owner.title}
                </AppText>
                <AppText
                    testID="details-owner-status"
                    variant="bodySm"
                    tone="muted"
                    numberOfLines={2}
                >
                    {owner.status}
                </AppText>
            </View>
        </View>
    );
}
