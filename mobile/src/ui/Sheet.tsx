import { useContext, type ReactNode } from "react";
import {
    KeyboardAvoidingView,
    Modal,
    Platform,
    Pressable,
    ScrollView,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import {
    SafeAreaInsetsContext,
    SafeAreaProvider,
    type EdgeInsets,
} from "react-native-safe-area-context";
import { PlaneProvider, radii, spacing, useTheme } from "../theme";
import { IconClose } from "../icons";
import { AppText } from "./AppText";
import { IconButton } from "./IconButton";
import { useKeyboardOpen } from "./useKeyboardOpen";

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };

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

function NativeSheetInsets({ children }: { children: ReactNode }) {
    const parent = useContext(SafeAreaInsetsContext);
    if (parent === null) {
        return (
            <SafeAreaInsetsContext.Provider value={ZERO_INSETS}>
                <SafeAreaProvider>{children}</SafeAreaProvider>
            </SafeAreaInsetsContext.Provider>
        );
    }
    return <SafeAreaProvider>{children}</SafeAreaProvider>;
}

function SheetWindow({
    onClose,
    title,
    description,
    children,
    footer,
    closeLabel = "Close",
    testID,
    style,
}: Omit<SheetProps, "visible">) {
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const keyboardOpen = useKeyboardOpen();
    const web = Platform.OS === "web";
    const topInset = web ? 0 : insets.top;
    const leftInset = web ? 0 : insets.left;
    const rightInset = web ? 0 : insets.right;
    const bottomInset = web || keyboardOpen ? 0 : insets.bottom;
    return (
        <KeyboardAvoidingView
            testID={testID === undefined ? undefined : `${testID}-kav`}
            behavior="padding"
            style={{ flex: 1 }}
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
                    testID={testID === undefined ? undefined : `${testID}-frame`}
                    style={{
                        flex: 1,
                        justifyContent: "flex-end",
                        paddingTop: topInset,
                    }}
                >
                    <View
                        testID={testID}
                        role="dialog"
                        aria-modal
                        accessibilityViewIsModal
                        accessibilityLabel={title}
                        style={[
                            {
                                width: "100%",
                                maxHeight: web ? "88%" : "100%",
                                paddingLeft: spacing.xl + leftInset,
                                paddingRight: spacing.xl + rightInset,
                                paddingTop: spacing.md,
                                paddingBottom: spacing.xxl + bottomInset,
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
                        <PlaneProvider plane="card">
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
                            <View
                                style={{
                                    flexDirection: "row",
                                    alignItems: "flex-start",
                                    gap: spacing.lg,
                                }}
                            >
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
                                    contentContainerStyle={{
                                        gap: spacing.lg,
                                        paddingVertical: spacing.lg,
                                    }}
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
                        </PlaneProvider>
                    </View>
                </View>
            </View>
        </KeyboardAvoidingView>
    );
}

export function Sheet(props: SheetProps) {
    return (
        <Modal
            visible={props.visible}
            transparent
            animationType="slide"
            statusBarTranslucent
            onRequestClose={props.onClose}
        >
            {Platform.OS === "web" ? (
                <SheetWindow {...props} />
            ) : (
                <NativeSheetInsets>
                    <SheetWindow {...props} />
                </NativeSheetInsets>
            )}
        </Modal>
    );
}
