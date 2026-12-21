import { useEffect, useState } from "react";
import {
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, spacing, useTheme, type ThemeTokens } from "../theme";
import {
    IconAlertCircle,
    IconAlertTriangle,
    IconCheckCircle,
    IconClose,
    IconInfo,
} from "../icons";
import { AppText } from "./AppText";
import { Button } from "./Button";
import { IconButton } from "./IconButton";

export type ToastTone = "info" | "success" | "warn" | "danger";

export type ToastProps = {
    tone?: ToastTone;
    title: string;
    description?: string;
    actionLabel?: string;
    onAction?: () => void;
    onDismiss?: () => void;
    dismissLabel?: string;
    duration?: number;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

const DEFAULT_DURATION_MS = 6000;

function toneIcon(tone: ToastTone, tokens: ThemeTokens) {
    switch (tone) {
        case "success":
            return <IconCheckCircle size={16} color={tokens.popSuccess} />;
        case "warn":
            return <IconAlertTriangle size={16} color={tokens.popWarnText} />;
        case "danger":
            return <IconAlertCircle size={16} color={tokens.popDanger} />;
        case "info":
            return <IconInfo size={16} color={tokens.popInfoStrong} />;
    }
}

export function Toast({
    tone = "info",
    title,
    description,
    actionLabel,
    onAction,
    onDismiss,
    dismissLabel = "Dismiss",
    duration = DEFAULT_DURATION_MS,
    testID,
    style,
}: ToastProps) {
    const { tokens } = useTheme();
    const [paused, setPaused] = useState(false);
    const alert = tone === "warn" || tone === "danger";

    useEffect(() => {
        if (onDismiss === undefined || duration <= 0 || paused) return undefined;
        const timer = setTimeout(onDismiss, duration);
        return () => {
            clearTimeout(timer);
        };
    }, [duration, onDismiss, paused]);

    return (
        <View
            testID={testID}
            role={alert ? "alert" : "status"}
            accessibilityLiveRegion={alert ? "assertive" : "polite"}
            onTouchStart={() => setPaused(true)}
            onTouchEnd={() => setPaused(false)}
            style={[
                {
                    flexDirection: "row",
                    alignItems: "flex-start",
                    gap: spacing.lg,
                    width: "100%",
                    maxWidth: 360,
                    alignSelf: "center",
                    paddingVertical: 10,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: tokens.popSurfaceRaised,
                    elevation: 6,
                    shadowOpacity: 0.2,
                    shadowRadius: 12,
                    shadowOffset: { width: 0, height: 4 },
                },
                style,
            ]}
        >
            <View style={{ marginTop: 1, flexShrink: 0 }}>{toneIcon(tone, tokens)}</View>
            <View style={{ flex: 1, minWidth: 0, gap: 2 }}>
                <AppText variant="bodyMd" style={{ fontWeight: "600" }}>
                    {title}
                </AppText>
                {description === undefined ? null : (
                    <AppText variant="bodySm" tone="secondary">
                        {description}
                    </AppText>
                )}
            </View>
            {actionLabel === undefined || onAction === undefined ? null : (
                <Button
                    variant="subtle"
                    size="sm"
                    onPress={() => {
                        onAction();
                        onDismiss?.();
                    }}
                >
                    {actionLabel}
                </Button>
            )}
            {onDismiss === undefined ? null : (
                <IconButton
                    testID={testID === undefined ? undefined : `${testID}-dismiss`}
                    label={dismissLabel}
                    variant="ghost"
                    onPress={onDismiss}
                >
                    <IconClose size={14} />
                </IconButton>
            )}
        </View>
    );
}
