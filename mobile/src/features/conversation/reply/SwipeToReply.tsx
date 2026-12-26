import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import {
    Animated,
    Easing,
    Platform,
    View,
    type GestureResponderEvent,
} from "react-native";
import Svg, { Path } from "react-native-svg";
import { useTheme } from "../../../theme";
import { useReducedMotion } from "../../../ui/useReducedMotion";
import { replyHaptic } from "./haptics";

export const SWIPE_START_PX = 12;
export const SWIPE_VERTICAL_CANCEL_PX = 10;
export const SWIPE_ARMED_PX = 56;
export const SWIPE_MAX_PX = 72;
export const SWIPE_RETURN_MS = 180;
export const SWIPE_LEFT_EDGE_PX = 24;
export const LONG_PRESS_MS = 450;
export const SWIPE_ARROW_SIZE = 32;
export const SWIPE_ARROW_ICON_SIZE = 18;

export type SwipePointerSource = "touch" | "mouse" | "other";

export type SwipeStartInput = {
    platform: string;
    startX: number;
    source: SwipePointerSource;
};

export function swipeStartAllowed(input: SwipeStartInput): boolean {
    if (!Number.isFinite(input.startX)) return false;
    if (input.startX < SWIPE_LEFT_EDGE_PX) return false;
    if (input.platform === "web" && input.source !== "touch") return false;
    return true;
}

export function swipeOffset(horizontalDx: number): number {
    if (!Number.isFinite(horizontalDx)) return 0;
    return Math.min(SWIPE_MAX_PX, Math.max(0, horizontalDx - SWIPE_START_PX));
}

export function isSwipeArmed(offset: number): boolean {
    return offset >= SWIPE_ARMED_PX;
}

export function swipeArrowProgress(offset: number): { opacity: number; scale: number } {
    const clamped = Math.min(SWIPE_MAX_PX, Math.max(0, offset));
    return {
        opacity: Math.min(1, clamped / 40),
        scale: 0.6 + 0.4 * Math.min(1, clamped / SWIPE_ARMED_PX),
    };
}

export function swipeMoveDecision(dx: number, dy: number): "start" | "cancel" | "wait" {
    if (Math.abs(dy) > SWIPE_VERTICAL_CANCEL_PX) return "cancel";
    if (dx > SWIPE_START_PX) return "start";
    return "wait";
}

export function pointerSourceOf(event: GestureResponderEvent, platform: string): SwipePointerSource {
    if (platform !== "web") return "touch";
    const type = (event.nativeEvent as { type?: unknown } | undefined)?.type;
    if (typeof type !== "string") return "other";
    if (type.startsWith("touch")) return "touch";
    if (type.startsWith("mouse")) return "mouse";
    return "other";
}

function touchPointOf(event: GestureResponderEvent): { pageX: number; pageY: number } | null {
    const native = event.nativeEvent as {
        touches?: ReadonlyArray<{ pageX?: unknown; pageY?: unknown }>;
        changedTouches?: ReadonlyArray<{ pageX?: unknown; pageY?: unknown }>;
        pageX?: unknown;
        pageY?: unknown;
    };
    const touch = native.touches?.[0] ?? native.changedTouches?.[0];
    const pageX = typeof touch?.pageX === "number" ? touch.pageX : native.pageX;
    const pageY = typeof touch?.pageY === "number" ? touch.pageY : native.pageY;
    if (typeof pageX !== "number" || typeof pageY !== "number") return null;
    return { pageX, pageY };
}

export type SwipeBlockHandle = {
    block: () => void;
    unblock: () => void;
};

export const SwipeBlockContext = createContext<SwipeBlockHandle | null>(null);

let activePressCount = 0;
const activePressListeners = new Set<() => void>();

function publishActivePress(): void {
    for (const listener of activePressListeners) {
        listener();
    }
}

export function hasActivePress(): boolean {
    return activePressCount > 0;
}

export function subscribeActivePress(listener: () => void): () => void {
    activePressListeners.add(listener);
    return () => {
        activePressListeners.delete(listener);
    };
}

export function useSwipeBlock(): SwipeBlockHandle | null {
    return useContext(SwipeBlockContext);
}

export function ReplyArrowIcon({ size = 20, color }: { size?: number; color: string }) {
    return (
        <Svg
            width={size}
            height={size}
            viewBox="0 0 24 24"
            fill="none"
            stroke={color}
            strokeWidth={2}
            strokeLinecap="round"
            strokeLinejoin="round"
            accessible={false}
        >
            <Path d="m9 17-6-6 6-6" />
            <Path d="M3 11h11a7 7 0 0 1 7 7v1" />
        </Svg>
    );
}

export type SwipeToReplyProps = {
    children: ReactNode;
    enabled: boolean;
    onReply?: () => void;
    onLongPress?: () => void;
    alignRight?: boolean;
    testID?: string;
};

export function SwipeToReply({
    children,
    enabled,
    onReply,
    onLongPress,
    alignRight = false,
    testID = "swipe-to-reply",
}: SwipeToReplyProps) {
    const { tokens } = useTheme();
    const reduceMotion = useReducedMotion();
    const animatedOffset = useRef(new Animated.Value(0)).current;
    const [armed, setArmed] = useState(false);
    const blockedRef = useRef(false);
    const startRef = useRef<{ x: number; y: number; allowed: boolean } | null>(null);
    const abandonedRef = useRef(false);
    const activeRef = useRef(false);
    const offsetRef = useRef(0);
    const armedRef = useRef(false);
    const longPressTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
    const longPressPendingRef = useRef(false);
    const pressedRef = useRef(false);
    const enabledRef = useRef(enabled);
    enabledRef.current = enabled;
    const onReplyRef = useRef(onReply);
    onReplyRef.current = onReply;
    const onLongPressRef = useRef(onLongPress);
    onLongPressRef.current = onLongPress;

    const endPress = useCallback(() => {
        if (!pressedRef.current) return;
        pressedRef.current = false;
        activePressCount = Math.max(0, activePressCount - 1);
        publishActivePress();
    }, []);

    const beginPress = useCallback(() => {
        if (pressedRef.current) return;
        pressedRef.current = true;
        activePressCount += 1;
        publishActivePress();
    }, []);

    const clearLongPress = useCallback(() => {
        longPressPendingRef.current = false;
        if (longPressTimerRef.current !== null) {
            clearTimeout(longPressTimerRef.current);
            longPressTimerRef.current = null;
        }
    }, []);

    useEffect(
        () => () => {
            clearLongPress();
            endPress();
        },
        [clearLongPress, endPress],
    );

    const blockHandle = useMemo<SwipeBlockHandle>(
        () => ({
            block: () => {
                blockedRef.current = true;
            },
            unblock: () => {
                blockedRef.current = false;
            },
        }),
        [],
    );

    const updateOffset = useCallback(
        (rawDx: number) => {
            const next = swipeOffset(rawDx);
            offsetRef.current = next;
            animatedOffset.setValue(next);
            const nextArmed = isSwipeArmed(next);
            if (nextArmed !== armedRef.current) {
                armedRef.current = nextArmed;
                setArmed(nextArmed);
                if (nextArmed) void replyHaptic();
            }
        },
        [animatedOffset],
    );

    const beginTouch = useCallback(
        (event: GestureResponderEvent) => {
            const point = touchPointOf(event);
            if (point === null) {
                startRef.current = null;
                return;
            }
            beginPress();
            const source = pointerSourceOf(event, Platform.OS);
            startRef.current = {
                x: point.pageX,
                y: point.pageY,
                allowed: swipeStartAllowed({ platform: Platform.OS, startX: point.pageX, source }),
            };
            abandonedRef.current = false;
            offsetRef.current = 0;
            activeRef.current = false;
            animatedOffset.setValue(0);
            if (armedRef.current) {
                armedRef.current = false;
                setArmed(false);
            }
            clearLongPress();
            if (onLongPressRef.current === undefined) return;
            longPressPendingRef.current = true;
            longPressTimerRef.current = setTimeout(() => {
                longPressTimerRef.current = null;
                if (!longPressPendingRef.current) return;
                longPressPendingRef.current = false;
                if (blockedRef.current || activeRef.current || abandonedRef.current) return;
                abandonedRef.current = true;
                onLongPressRef.current?.();
            }, LONG_PRESS_MS);
        },
        [animatedOffset, clearLongPress],
    );

    const handleStartShouldSetCapture = useCallback(
        (event: GestureResponderEvent) => {
            beginTouch(event);
            return false;
        },
        [beginTouch],
    );

    const handleMoveShouldSet = useCallback(
        (event: GestureResponderEvent) => {
            const start = startRef.current;
            const point = touchPointOf(event);
            if (start === null || point === null || abandonedRef.current) return false;
            if (blockedRef.current) {
                abandonedRef.current = true;
                clearLongPress();
                return false;
            }
            const dx = point.pageX - start.x;
            const dy = point.pageY - start.y;
            if (Math.abs(dx) > SWIPE_VERTICAL_CANCEL_PX || Math.abs(dy) > SWIPE_VERTICAL_CANCEL_PX) {
                clearLongPress();
            }
            const decision = swipeMoveDecision(dx, dy);
            if (decision === "cancel") {
                abandonedRef.current = true;
                return false;
            }
            if (decision === "wait") return false;
            if (!enabledRef.current || !start.allowed || onReplyRef.current === undefined) {
                abandonedRef.current = true;
                return false;
            }
            clearLongPress();
            activeRef.current = true;
            updateOffset(dx);
            return true;
        },
        [clearLongPress, updateOffset],
    );

    const handleResponderGrant = useCallback(() => {
        clearLongPress();
        activeRef.current = true;
    }, [clearLongPress]);

    const handleResponderMove = useCallback(
        (event: GestureResponderEvent) => {
            if (!activeRef.current) return;
            const start = startRef.current;
            const point = touchPointOf(event);
            if (start === null || point === null) return;
            updateOffset(point.pageX - start.x);
        },
        [updateOffset],
    );

    const finish = useCallback(
        (reply: boolean) => {
            const wasActive = activeRef.current;
            const shouldReply = reply && wasActive && isSwipeArmed(offsetRef.current);
            activeRef.current = false;
            clearLongPress();
            blockedRef.current = false;
            startRef.current = null;
            offsetRef.current = 0;
            if (armedRef.current) {
                armedRef.current = false;
                setArmed(false);
            }
            if (wasActive) {
                Animated.timing(animatedOffset, {
                    toValue: 0,
                    duration: reduceMotion ? 0 : SWIPE_RETURN_MS,
                    easing: Easing.out(Easing.quad),
                    useNativeDriver: false,
                }).start();
            }
            if (shouldReply) onReplyRef.current?.();
            endPress();
        },
        [animatedOffset, clearLongPress, endPress, reduceMotion],
    );

    const handleResponderRelease = useCallback(() => finish(true), [finish]);
    const handleResponderTerminate = useCallback(() => finish(false), [finish]);
    const handleTerminationRequest = useCallback(() => !activeRef.current, []);
    const handlePointerEnd = useCallback(() => {
        clearLongPress();
        endPress();
        if (activeRef.current) return;
        startRef.current = null;
        abandonedRef.current = false;
        blockedRef.current = false;
    }, [clearLongPress, endPress]);
    const handleTouchEnd = useCallback(() => {
        clearLongPress();
        endPress();
        if (activeRef.current) return;
        startRef.current = null;
        abandonedRef.current = false;
        blockedRef.current = false;
    }, [clearLongPress, endPress]);
    const interactive = enabled || onLongPress !== undefined;

    const arrowOpacity = animatedOffset.interpolate({
        inputRange: [0, 40],
        outputRange: [0, 1],
        extrapolate: "clamp",
    });
    const arrowScale = animatedOffset.interpolate({
        inputRange: [0, SWIPE_ARMED_PX],
        outputRange: [0.6, 1],
        extrapolate: "clamp",
    });
    const bubbleStyle = {
        alignSelf: "stretch" as const,
        minWidth: 0,
        alignItems: alignRight ? ("flex-end" as const) : ("flex-start" as const),
        transform: [{ translateX: animatedOffset }],
        zIndex: 1,
    };

    return (
        <SwipeBlockContext.Provider value={blockHandle}>
            <View
                testID={testID}
                onStartShouldSetResponderCapture={interactive ? handleStartShouldSetCapture : undefined}
                onStartShouldSetResponder={interactive ? () => false : undefined}
                onMoveShouldSetResponder={interactive ? handleMoveShouldSet : undefined}
                onResponderGrant={interactive ? handleResponderGrant : undefined}
                onResponderMove={interactive ? handleResponderMove : undefined}
                onResponderRelease={interactive ? handleResponderRelease : undefined}
                onResponderTerminate={interactive ? handleResponderTerminate : undefined}
                onResponderTerminationRequest={interactive ? handleTerminationRequest : undefined}
                onTouchEnd={interactive ? handleTouchEnd : undefined}
                onTouchCancel={interactive ? handleTouchEnd : undefined}
                onPointerUp={interactive ? handlePointerEnd : undefined}
                onPointerLeave={interactive ? handlePointerEnd : undefined}
                onPointerCancel={interactive ? handlePointerEnd : undefined}
                style={{
                    width: "100%",
                    flex: 1,
                    minWidth: 0,
                    position: "relative",
                    alignItems: alignRight ? "flex-end" : "flex-start",
                }}
            >
                <Animated.View
                    testID={`${testID}-arrow`}
                    pointerEvents="none"
                    style={{
                        position: "absolute",
                        left: 0,
                        top: "50%",
                        marginTop: -SWIPE_ARROW_SIZE / 2,
                        width: SWIPE_ARROW_SIZE,
                        height: SWIPE_ARROW_SIZE,
                        borderRadius: SWIPE_ARROW_SIZE / 2,
                        alignItems: "center",
                        justifyContent: "center",
                        backgroundColor: armed ? tokens.pophAccentInk : tokens.popSurfaceCard,
                        opacity: arrowOpacity,
                        transform: [{ scale: arrowScale }],
                        zIndex: 0,
                    }}
                >
                    <ReplyArrowIcon
                        size={SWIPE_ARROW_ICON_SIZE}
                        color={armed ? tokens.popOnIdentity : tokens.popTextSecondary}
                    />
                </Animated.View>
                <Animated.View style={bubbleStyle}>{children}</Animated.View>
            </View>
        </SwipeBlockContext.Provider>
    );
}
