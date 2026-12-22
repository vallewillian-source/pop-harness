import type { ReactNode } from "react";
import { View } from "react-native";
import { IconChevronLeft } from "../../icons";
import { sizes, spacing, useTheme } from "../../theme";
import { AppText, IconButton } from "../../ui";

export type ConversationTopBarProps = {
    testID?: string;
    backLabel: string;
    backTestID?: string;
    onBack?: () => void;
    leading?: ReactNode;
    title?: string;
    titleTestID?: string;
    secondary?: ReactNode;
    trailing?: ReactNode;
};

export function ConversationTopBar({
    testID,
    backLabel,
    backTestID,
    onBack,
    leading,
    title,
    titleTestID,
    secondary,
    trailing,
}: ConversationTopBarProps) {
    const { tokens } = useTheme();
    return (
        <View
            testID={testID}
            style={{
                flexDirection: "row",
                alignItems: "center",
                minHeight: sizes.topbarHeight,
                paddingHorizontal: spacing.xs,
                backgroundColor: tokens.popSurfacePanel,
            }}
        >
            <IconButton
                testID={backTestID}
                label={backLabel}
                variant="ghost"
                onPress={onBack}
            >
                <IconChevronLeft size={20} />
            </IconButton>
            {leading === undefined || leading === null ? null : (
                <View style={{ marginLeft: spacing.xs }}>{leading}</View>
            )}
            {title === undefined ? null : (
                <View style={{ flex: 1, minWidth: 0, marginLeft: spacing.md }}>
                    <AppText
                        testID={titleTestID}
                        variant="titleSm"
                        tone="primary"
                        numberOfLines={1}
                        accessibilityRole="header"
                    >
                        {title}
                    </AppText>
                    {secondary === undefined || secondary === null ? null : secondary}
                </View>
            )}
            {trailing === undefined || trailing === null ? null : (
                <View
                    style={{
                        flexDirection: "row",
                        alignItems: "center",
                        marginLeft: spacing.xs,
                    }}
                >
                    {trailing}
                </View>
            )}
        </View>
    );
}
