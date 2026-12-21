import type { ReactNode } from "react";
import {
    Modal,
    Pressable,
    ScrollView,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, spacing, useTheme } from "../theme";
import { IconClose } from "../icons";
import { AppText } from "./AppText";
import { IconButton } from "./IconButton";

export type SheetProps = {
    visible: boolean;
    onClose: () => void;
    title: string;
    description?: string;
    children?: ReactNode;
    footer?: ReactNode;
    closeLabel?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function Sheet({
    visible,
    onClose,
    title,
    description,
    children,
    footer,
    closeLabel = "Close",
    testID,
    style,
}: SheetProps) {
    const { tokens } = useTheme();
    return (
        <Modal
            visible={visible}
            transparent
            animationType="slide"
            statusBarTranslucent
            onRequestClose={onClose}
        >
            <View style={{ flex: 1, justifyContent: "flex-end" }}>
                <Pressable
                    testID={testID === undefined ? undefined : `${testID}-backdrop`}
                    importantForAccessibility="no"
                    aria-hidden
                    onPress={onClose}
                    style={{
                        position: "absolute",
                        top: 0,
                        right: 0,
                        bottom: 0,
                        left: 0,
                        backgroundColor: tokens.popBg,
                        opacity: 0.55,
                    }}
                />
                <View
                    testID={testID}
                    role="dialog"
                    aria-modal
                    accessibilityViewIsModal
                    accessibilityLabel={title}
                    style={[
                        {
                            width: "100%",
                            maxHeight: "88%",
                            paddingHorizontal: spacing.xl,
                            paddingTop: spacing.md,
                            paddingBottom: spacing.xxl,
                            borderTopLeftRadius: radii.card,
                            borderTopRightRadius: radii.card,
                            backgroundColor: tokens.popSurfaceRaised,
                            elevation: 12,
                            shadowOpacity: 0.2,
                            shadowRadius: 12,
                            shadowOffset: { width: 0, height: 4 },
                        },
                        style,
                    ]}
                >
                    <View
                        accessibilityElementsHidden
                        importantForAccessibility="no-hide-descendants"
                        style={{
                            width: 36,
                            height: 4,
                            alignSelf: "center",
                            marginBottom: spacing.lg,
                            borderRadius: radii.full,
                            backgroundColor: tokens.popLine,
                        }}
                    />
                    <View style={{ flexDirection: "row", alignItems: "flex-start", gap: spacing.lg }}>
                        <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                            <AppText
                                variant="titleMd"
                                tone="primary"
                                accessibilityRole="header"
                            >
                                {title}
                            </AppText>
                            {description === undefined ? null : (
                                <AppText variant="bodySm" tone="secondary">
                                    {description}
                                </AppText>
                            )}
                        </View>
                        <IconButton
                            testID={testID === undefined ? undefined : `${testID}-close`}
                            label={closeLabel}
                            variant="ghost"
                            onPress={onClose}
                        >
                            <IconClose size={16} />
                        </IconButton>
                    </View>
                    {children === undefined ? null : (
                        <ScrollView
                            style={{ flexGrow: 0 }}
                            contentContainerStyle={{ gap: spacing.lg, paddingVertical: spacing.lg }}
                            showsVerticalScrollIndicator={false}
                            keyboardShouldPersistTaps="handled"
                        >
                            {children}
                        </ScrollView>
                    )}
                    {footer === undefined ? null : (
                        <View
                            style={{
                                flexDirection: "row",
                                flexWrap: "wrap",
                                justifyContent: "flex-end",
                                gap: spacing.md,
                                paddingTop: spacing.lg,
                            }}
                        >
                            {footer}
                        </View>
                    )}
                </View>
            </View>
        </Modal>
    );
}
