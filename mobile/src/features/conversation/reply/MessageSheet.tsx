import { useContext, useEffect, useRef } from "react";
import { Pressable, View } from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useI18n } from "../../../i18n";
import { IconCopy } from "../../../icons";
import { radii, spacing, useTheme } from "../../../theme";
import { AppText } from "../../../ui";
import { hasActivePress, ReplyArrowIcon, subscribeActivePress } from "./SwipeToReply";

export const SHEET_ITEM_HEIGHT = 52;
export const SHEET_RADIUS = 16;
export const SHEET_ICON_SIZE = 20;

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };

export type MessageSheetProps = {
    visible: boolean;
    canReply: boolean;
    canCopy: boolean;
    onReply: () => void;
    onCopy: () => void;
    onClose: () => void;
    testID?: string;
};

export function MessageSheet({
    visible,
    canReply,
    canCopy,
    onReply,
    onCopy,
    onClose,
    testID = "message-sheet",
}: MessageSheetProps) {
    const { translate } = useI18n();
    const { tokens, fontFamilies } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const armedRef = useRef(true);
    const wasVisibleRef = useRef(false);
    if (visible && !wasVisibleRef.current) {
        armedRef.current = !hasActivePress();
    }
    wasVisibleRef.current = visible;
    useEffect(() => {
        if (!visible) return;
        let timer: ReturnType<typeof setTimeout> | null = null;
        const clearTimer = () => {
            if (timer !== null) {
                clearTimeout(timer);
                timer = null;
            }
        };
        const scheduleUnlock = () => {
            clearTimer();
            timer = setTimeout(() => {
                timer = null;
                armedRef.current = true;
            }, 500);
        };
        const sync = () => {
            if (hasActivePress()) {
                clearTimer();
                return;
            }
            scheduleUnlock();
        };
        sync();
        const unsubscribe = subscribeActivePress(sync);
        return () => {
            unsubscribe();
            clearTimer();
        };
    }, [visible]);
    const armSheet = () => {
        armedRef.current = true;
    };
    if (!visible || (!canReply && !canCopy)) return null;
    const itemText = {
        fontFamily: fontFamilies.sansRegular,
        fontSize: 15,
        lineHeight: 20,
        color: tokens.popTextPrimary,
    };
    const itemStyle = ({ pressed }: { pressed: boolean }) => ({
        width: "100%" as const,
        height: SHEET_ITEM_HEIGHT,
        flexDirection: "row" as const,
        alignItems: "center" as const,
        gap: 14,
        paddingHorizontal: 14,
        borderRadius: 10,
        backgroundColor: pressed ? tokens.popSurfaceHover : "transparent",
    });
    return (
        <View
            testID={testID}
            onPointerDown={armSheet}
            onTouchStart={armSheet}
            style={{
                position: "absolute",
                top: 0,
                right: 0,
                bottom: 0,
                left: 0,
                zIndex: 20,
                justifyContent: "flex-end",
            }}
        >
            <View
                testID={`${testID}-backdrop`}
                importantForAccessibility="no"
                aria-hidden
                onStartShouldSetResponder={() => {
                    armSheet();
                    return true;
                }}
                onResponderRelease={() => {
                    if (!armedRef.current) return;
                    onClose();
                }}
                style={{
                    position: "absolute",
                    top: 0,
                    right: 0,
                    bottom: 0,
                    left: 0,
                    backgroundColor: "rgba(16, 18, 20, 0.5)",
                }}
            />
            <View
                testID={`${testID}-panel`}
                role="menu"
                accessibilityViewIsModal
                style={{
                    width: "100%",
                    paddingTop: spacing.md,
                    paddingHorizontal: spacing.md,
                    paddingBottom: spacing.xl + insets.bottom,
                    borderTopLeftRadius: SHEET_RADIUS,
                    borderTopRightRadius: SHEET_RADIUS,
                    backgroundColor: tokens.popSurfaceCard,
                }}
            >
                <View
                    testID={`${testID}-handle`}
                    accessibilityElementsHidden
                    importantForAccessibility="no-hide-descendants"
                    style={{
                        width: 36,
                        height: 4,
                        alignSelf: "center",
                        marginTop: spacing.xs,
                        marginBottom: spacing.md,
                        borderRadius: radii.chip,
                        backgroundColor: tokens.popLineStrong,
                    }}
                />
                {canReply ? (
                    <Pressable
                        testID={`${testID}-reply`}
                        accessibilityRole="button"
                        accessibilityLabel={translate("conversation.reply.action")}
                        onPointerDown={armSheet}
                        onTouchStart={armSheet}
                        onPress={() => {
                            if (!armedRef.current) return;
                            onReply();
                            onClose();
                        }}
                        style={itemStyle}
                    >
                        <ReplyArrowIcon size={SHEET_ICON_SIZE} color={tokens.popTextPrimary} />
                        <AppText style={itemText}>
                            {translate("conversation.reply.action")}
                        </AppText>
                    </Pressable>
                ) : null}
                {canCopy ? (
                    <Pressable
                        testID={`${testID}-copy`}
                        accessibilityRole="button"
                        accessibilityLabel={translate("conversation.reply.copy")}
                        onPointerDown={armSheet}
                        onTouchStart={armSheet}
                        onPress={() => {
                            if (!armedRef.current) return;
                            onCopy();
                            onClose();
                        }}
                        style={itemStyle}
                    >
                        <IconCopy size={SHEET_ICON_SIZE} color={tokens.popTextPrimary} />
                        <AppText style={itemText}>
                            {translate("conversation.reply.copy")}
                        </AppText>
                    </Pressable>
                ) : null}
            </View>
        </View>
    );
}
