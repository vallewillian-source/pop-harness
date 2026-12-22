import { useEffect, useRef, useState } from "react";
import {
    AccessibilityInfo,
    ActivityIndicator,
    Animated,
    Pressable,
    View,
} from "react-native";
import { useI18n } from "../i18n";
import { IconAlertTriangle } from "../icons";
import { spacing, useTheme } from "../theme";
import { AppText } from "../ui";
import { useReducedMotion } from "../ui/useReducedMotion";
import {
    CONNECTION_BAR_ANIMATION_MS,
    useConnectionBar,
    type ConnectionBarPhase,
} from "./useConnectionBar";

const BAR_HEIGHT = 32;
const BAR_ACTION_HEIGHT = 44;

function labelKey(phase: ConnectionBarPhase): string | null {
    if (phase === "connecting") return "shell.connecting";
    if (phase === "reconnecting") return "shell.reconnecting";
    if (phase === "failed") return "shell.noConnection";
    return null;
}

function actionKey(phase: ConnectionBarPhase): string | null {
    if (phase === "failed") return "shell.reconnect";
    if (phase === "reconnecting") return "shell.tryNow";
    return null;
}

function hasAction(phase: ConnectionBarPhase, showAction: boolean): boolean {
    return phase === "failed" || (phase === "reconnecting" && showAction);
}

export function ConnectionBar() {
    const { phase, showAction, reconnect } = useConnectionBar();
    const reducedMotion = useReducedMotion();
    const { translate } = useI18n();
    const { tokens } = useTheme();
    const height = useRef(new Animated.Value(0)).current;
    const animatedTarget = useRef(0);
    const [lastShown, setLastShown] = useState<{
        phase: ConnectionBarPhase;
        showAction: boolean;
    }>({ phase: "hidden", showAction: false });

    const actionVisible = hasAction(phase, showAction);
    const targetHeight = phase === "hidden" ? 0 : actionVisible ? BAR_ACTION_HEIGHT : BAR_HEIGHT;

    useEffect(() => {
        if (phase === "hidden") return;
        setLastShown({ phase, showAction });
    }, [phase, showAction]);

    useEffect(() => {
        if (reducedMotion) {
            height.stopAnimation();
            height.setValue(targetHeight);
            animatedTarget.current = targetHeight;
            if (targetHeight === 0) {
                setLastShown({ phase: "hidden", showAction: false });
            }
            return;
        }
        if (animatedTarget.current === targetHeight) return;
        animatedTarget.current = targetHeight;
        const animation = Animated.timing(height, {
            toValue: targetHeight,
            duration: CONNECTION_BAR_ANIMATION_MS,
            useNativeDriver: false,
        });
        animation.start(({ finished }) => {
            if (finished && targetHeight === 0) {
                setLastShown({ phase: "hidden", showAction: false });
            }
        });
        return () => {
            animation.stop();
        };
    }, [height, reducedMotion, targetHeight]);

    const label = phase === "hidden" ? null : translate(labelKey(phase) ?? "shell.connecting");
    const actionLabel = actionVisible
        ? translate(actionKey(phase) ?? "shell.reconnect")
        : null;
    const lastAnnouncement = useRef<string | null>(null);

    useEffect(() => {
        if (label === null) {
            lastAnnouncement.current = null;
            return;
        }
        const text = actionLabel === null ? label : `${label}. ${actionLabel}`;
        if (lastAnnouncement.current === text) return;
        lastAnnouncement.current = text;
        AccessibilityInfo.announceForAccessibility(text);
    }, [actionLabel, label]);

    const displayPhase = phase === "hidden" ? lastShown.phase : phase;
    const displayActionVisible =
        phase === "hidden"
            ? hasAction(lastShown.phase, lastShown.showAction)
            : actionVisible;
    const displayLabel =
        displayPhase === "hidden"
            ? null
            : translate(labelKey(displayPhase) ?? "shell.connecting");
    const displayActionLabel = !displayActionVisible
        ? null
        : translate(actionKey(displayPhase) ?? "shell.reconnect");
    const interactive = actionVisible;
    const rowStyle = {
        height: displayActionVisible ? BAR_ACTION_HEIGHT : BAR_HEIGHT,
        flexDirection: "row" as const,
        alignItems: "center" as const,
        justifyContent: "center" as const,
        gap: spacing.sm,
        paddingHorizontal: spacing.lg,
        alignSelf: "stretch" as const,
    };
    const content =
        displayLabel === null ? null : (
            <>
                {displayPhase === "failed" ? (
                    <View testID="connection-bar-alert">
                        <IconAlertTriangle size={14} color={tokens.popDanger} />
                    </View>
                ) : (
                    <ActivityIndicator
                        testID="connection-bar-spinner"
                        size={14}
                        color={tokens.pophAccentInk}
                    />
                )}
                <AppText
                    testID="connection-bar-label"
                    variant="bodySm"
                    tone={displayPhase === "failed" ? "primary" : "secondary"}
                    numberOfLines={1}
                >
                    {displayLabel}
                </AppText>
                {displayActionLabel === null ? null : (
                    <AppText testID="connection-bar-action" variant="labelMd" tone="accentInk">
                        {displayActionLabel}
                    </AppText>
                )}
            </>
        );

    return (
        <Animated.View
            testID="connection-bar-frame"
            accessibilityElementsHidden={phase === "hidden"}
            importantForAccessibility={phase === "hidden" ? "no-hide-descendants" : "auto"}
            style={{
                height: reducedMotion ? targetHeight : height,
                overflow: "hidden",
                backgroundColor: tokens.popSurfacePanel,
            }}
        >
            {content === null ? null : interactive ? (
                <Pressable
                    testID="connection-bar"
                    accessibilityRole="button"
                    accessibilityLabel={
                        label === null
                            ? undefined
                            : actionLabel === null
                              ? label
                              : `${label}. ${actionLabel}`
                    }
                    onPress={reconnect}
                    style={rowStyle}
                >
                    {content}
                </Pressable>
            ) : (
                <View testID="connection-bar" accessibilityLabel={label ?? undefined} style={rowStyle}>
                    {content}
                </View>
            )}
        </Animated.View>
    );
}
