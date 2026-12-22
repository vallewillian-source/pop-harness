import { useContext, type ReactNode } from "react";
import {
    ScrollView,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { spacing, useTheme } from "../theme";
import { IconChevronLeft } from "../icons";
import { AppText } from "./AppText";
import { IconButton } from "./IconButton";

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };

export type ScreenProps = {
    title?: string;
    eyebrow?: string;
    description?: string;
    onBack?: () => void;
    backLabel?: string;
    headerRight?: ReactNode;
    header?: ReactNode;
    tabs?: ReactNode;
    footer?: ReactNode;
    scroll?: boolean;
    padded?: boolean;
    children?: ReactNode;
    testID?: string;
    style?: StyleProp<ViewStyle>;
    contentStyle?: StyleProp<ViewStyle>;
};

export function Screen({
    title,
    eyebrow,
    description,
    onBack,
    backLabel = "Back",
    headerRight,
    header,
    tabs,
    footer,
    scroll = true,
    padded = true,
    children,
    testID,
    style,
    contentStyle,
}: ScreenProps) {
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const horizontal = padded ? spacing.xl : 0;
    const hasHeader =
        header !== undefined ||
        title !== undefined ||
        eyebrow !== undefined ||
        description !== undefined ||
        onBack !== undefined ||
        headerRight !== undefined ||
        tabs !== undefined;
    const content = (
        <>
            {children}
        </>
    );
    return (
        <View
            testID={testID}
            role="main"
            style={[
                {
                    flex: 1,
                    backgroundColor: tokens.popBg,
                    paddingTop: insets.top,
                    paddingRight: insets.right,
                    paddingBottom: insets.bottom,
                    paddingLeft: insets.left,
                },
                style,
            ]}
        >
            {hasHeader ? (
                <View
                    style={{
                        paddingHorizontal: horizontal,
                        paddingTop: spacing.xl,
                        paddingBottom: spacing.md,
                        gap: spacing.md,
                    }}
                >
                    {header ?? (
                        <View
                            style={{
                                flexDirection: "row",
                                alignItems: "flex-start",
                                gap: spacing.md,
                            }}
                        >
                            {onBack === undefined ? null : (
                                <IconButton
                                    testID={testID === undefined ? undefined : `${testID}-back`}
                                    label={backLabel}
                                    variant="ghost"
                                    onPress={onBack}
                                >
                                    <IconChevronLeft size={18} />
                                </IconButton>
                            )}
                            {title === undefined &&
                            eyebrow === undefined &&
                            description === undefined ? null : (
                                <View style={{ flex: 1, minWidth: 0, gap: spacing.xs }}>
                                    {eyebrow === undefined ? null : (
                                        <AppText variant="labelCaps" tone="muted">
                                            {eyebrow}
                                        </AppText>
                                    )}
                                    {title === undefined ? null : (
                                        <AppText
                                            variant="displaySm"
                                            tone="primary"
                                            accessibilityRole="header"
                                        >
                                            {title}
                                        </AppText>
                                    )}
                                    {description === undefined ? null : (
                                        <AppText variant="bodyMd" tone="secondary">
                                            {description}
                                        </AppText>
                                    )}
                                </View>
                            )}
                            {headerRight}
                        </View>
                    )}
                    {tabs === undefined ? null : <View>{tabs}</View>}
                </View>
            ) : null}
            {scroll ? (
                <ScrollView
                    testID={testID === undefined ? undefined : `${testID}-scroll`}
                    style={{ flex: 1 }}
                    contentContainerStyle={[
                        {
                            paddingHorizontal: horizontal,
                            paddingBottom: spacing.xl,
                            gap: spacing.xl,
                            alignItems: "stretch",
                        },
                        contentStyle,
                    ]}
                    showsVerticalScrollIndicator={false}
                    keyboardShouldPersistTaps="handled"
                >
                    {content}
                </ScrollView>
            ) : (
                <View
                    testID={testID === undefined ? undefined : `${testID}-content`}
                    style={[
                        {
                            flex: 1,
                            paddingHorizontal: horizontal,
                            paddingBottom: spacing.xl,
                            gap: spacing.xl,
                            alignItems: "stretch",
                        },
                        contentStyle,
                    ]}
                >
                    {content}
                </View>
            )}
            {footer === undefined ? null : (
                <View
                    style={{
                        paddingHorizontal: horizontal,
                        paddingVertical: spacing.xl,
                        borderTopWidth: 1,
                        borderTopColor: tokens.popLine,
                        backgroundColor: tokens.popBg,
                    }}
                >
                    {footer}
                </View>
            )}
        </View>
    );
}
