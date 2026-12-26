import { useEffect, useRef } from "react";
import {
    AccessibilityInfo,
    Pressable,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { replySummary } from "@console/replies/replySummary";
import type { ReplyTarget } from "@console/replies/types";
import { useI18n } from "../../../i18n";
import { IconClose } from "../../../icons";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText } from "../../../ui";
import { ReplyQuote } from "./ReplyQuote";

export const REPLY_BANNER_RADIUS = 14;
export const REPLY_BANNER_MIN_HEIGHT = 60;
export const REPLY_BANNER_CANCEL_SIZE = 44;
export const REPLY_BANNER_PADDING = 6;
export const REPLY_BANNER_CANCEL_ICON_SIZE = 18;
export const REPLY_BANNER_LINE_CLAMP = 2;

export type ReplyBannerProps = {
    reply: ReplyTarget;
    currentMemberId?: string | null;
    isOwnerPersonalLine?: boolean;
    onCancel: () => void;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function ReplyBanner({
    reply,
    currentMemberId = null,
    isOwnerPersonalLine = false,
    onCancel,
    testID = "reply-banner",
    style,
}: ReplyBannerProps) {
    const { locale, translate } = useI18n();
    const { tokens } = useTheme();
    const summary = replySummary(reply, locale, { currentMemberId, isOwnerPersonalLine });
    const name = summary.name ?? "";
    const announcement =
        name === ""
            ? translate("conversation.reply.unavailable")
            : translate("conversation.reply.replyingTo", { name });
    const announcementRef = useRef(announcement);
    announcementRef.current = announcement;

    useEffect(() => {
        try {
            AccessibilityInfo.announceForAccessibility?.(announcementRef.current);
        } catch {
            return;
        }
    }, [reply.message_id]);

    return (
        <View
            testID={testID}
            style={[
                {
                    alignSelf: "stretch",
                    flexDirection: "row",
                    alignItems: "center",
                    minHeight: REPLY_BANNER_MIN_HEIGHT,
                    paddingTop: REPLY_BANNER_PADDING,
                    paddingBottom: REPLY_BANNER_PADDING,
                    paddingLeft: REPLY_BANNER_PADDING,
                    maxWidth: "100%",
                    borderRadius: REPLY_BANNER_RADIUS,
                    backgroundColor: tokens.popSurfaceCard,
                },
                style,
            ]}
        >
            <View style={{ flex: 1, minWidth: 0 }}>
                <ReplyQuote
                    testID={`${testID}-quote`}
                    reply={reply}
                    currentMemberId={currentMemberId}
                    isOwnerPersonalLine={isOwnerPersonalLine}
                    lineClamp={REPLY_BANNER_LINE_CLAMP}
                />
            </View>
            <Pressable
                testID={`${testID}-cancel`}
                accessibilityRole="button"
                accessibilityLabel={translate("conversation.reply.cancel")}
                onPress={onCancel}
                style={({ pressed }) => ({
                    width: REPLY_BANNER_CANCEL_SIZE,
                    height: REPLY_BANNER_CANCEL_SIZE,
                    alignItems: "center",
                    justifyContent: "center",
                    borderRadius: radii.full,
                    backgroundColor: pressed ? tokens.popSurfaceHover : "transparent",
                })}
            >
                <IconClose size={REPLY_BANNER_CANCEL_ICON_SIZE} color={tokens.popTextSecondary} />
            </Pressable>
            <View
                testID={`${testID}-announcement`}
                role="status"
                accessibilityLiveRegion="polite"
                style={{
                    position: "absolute",
                    width: 1,
                    height: 1,
                    overflow: "hidden",
                    opacity: 0,
                }}
            >
                <AppText>{announcement}</AppText>
            </View>
        </View>
    );
}
