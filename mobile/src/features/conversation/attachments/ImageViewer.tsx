import { useCallback, useContext, useEffect, useMemo, useRef, useState } from "react";
import {
    ActivityIndicator,
    Image,
    Modal,
    Platform,
    Pressable,
    useWindowDimensions,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import {
    GestureDetector,
    GestureHandlerRootView,
    useExclusiveGestures,
    usePanGesture,
    usePinchGesture,
    useSimultaneousGestures,
    useTapGesture,
    type GestureTouchEvent,
} from "react-native-gesture-handler";
import Animated, {
    cancelAnimation,
    useAnimatedStyle,
    useSharedValue,
    withTiming,
} from "react-native-reanimated";
import {
    SafeAreaInsetsContext,
    SafeAreaProvider,
    type EdgeInsets,
} from "react-native-safe-area-context";
import type { ConversationAttachment } from "@console/api/conversation";
import { formatFileSize } from "@console/api/conversationFiles";
import { useI18n } from "../../../i18n";
import { IconClose, IconDownload } from "../../../icons";
import { darkTokens, radii, spacing } from "../../../theme";
import { AppText } from "../../../ui";
import { useReducedMotion } from "../../../ui/useReducedMotion";
import { downloadAttachmentSource, useAttachmentSource } from "./attachmentSource";
import {
    cacheImageSize,
    dimensionsFromLoadEvent,
    getCachedImageSize,
    type ImageDimensions,
} from "./imageLayout";
import {
    clampScale,
    clampTranslation,
    doubleTapTransform,
    dragOffset,
    fitImageSize,
    pinchStepTransform,
    rotationTransform,
    shouldCloseFromDrag,
    zoomAt,
    type Point,
    type ViewerTransform,
} from "./viewerMath";

export type ImageViewerProps = {
    visible: boolean;
    onClose: () => void;
    orgId: string;
    conversationId: string;
    attachment: ConversationAttachment;
    authorName?: string;
    timeLabel?: string;
};

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };
const CONTROL_SIZE = 44;

type WebKeyEvent = {
    key: string;
    preventDefault?: () => void;
    stopPropagation?: () => void;
};

type WebDocument = {
    addEventListener: (
        type: string,
        listener: (event: WebKeyEvent) => void,
        capture?: boolean,
    ) => void;
    removeEventListener: (
        type: string,
        listener: (event: WebKeyEvent) => void,
        capture?: boolean,
    ) => void;
};

type WebWheelEvent = {
    deltaY: number;
    clientX: number;
    clientY: number;
    preventDefault?: () => void;
};

type WebElement = {
    addEventListener: (
        type: string,
        listener: (event: WebWheelEvent) => void,
        options?: unknown,
    ) => void;
    removeEventListener: (type: string, listener: (event: WebWheelEvent) => void) => void;
    getBoundingClientRect?: () => { left: number; top: number; width: number; height: number };
};

function webDocument(): WebDocument | null {
    const root = globalThis as { document?: WebDocument };
    return root.document ?? null;
}

function NativeViewerInsets({ children }: { children: React.ReactNode }) {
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

function ViewerWindow({
    onClose,
    orgId,
    conversationId,
    attachment,
    authorName = "—",
    timeLabel = "",
}: Omit<ImageViewerProps, "visible">) {
    const { translate } = useI18n();
    const windowSize = useWindowDimensions();
    const contextInsets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const insets = Platform.OS === "web" ? ZERO_INSETS : contextInsets;
    const validId = attachment.id !== "" && !attachment.id.startsWith("attachment-");
    const source = useAttachmentSource({
        orgId,
        conversationId,
        attachmentId: attachment.id,
        enabled: validId,
    });
    const [manualError, setManualError] = useState(false);
    const [loaded, setLoaded] = useState(false);
    const [dimensions, setDimensions] = useState<ImageDimensions | null>(() =>
        getCachedImageSize(attachment.id),
    );
    const [attempt, setAttempt] = useState(0);
    const [controlsVisible, setControlsVisible] = useState(true);
    const [downloading, setDownloading] = useState(false);
    const reducedMotion = useReducedMotion();
    const scale = useSharedValue(1);
    const translateX = useSharedValue(0);
    const translateY = useSharedValue(0);
    const dragY = useSharedValue(0);
    const scaleRef = useRef(1);
    const translateXRef = useRef(0);
    const translateYRef = useRef(0);
    const dragYRef = useRef(0);
    const reducedMotionRef = useRef(reducedMotion);
    reducedMotionRef.current = reducedMotion;
    const onCloseRef = useRef(onClose);
    onCloseRef.current = onClose;
    const viewport = { width: windowSize.width, height: windowSize.height };
    const viewportRef = useRef(viewport);
    viewportRef.current = viewport;
    const rotationRef = useRef({ width: viewport.width, height: viewport.height });
    const fitted = dimensions === null ? { width: 0, height: 0 } : fitImageSize(dimensions, viewport);
    const fittedRef = useRef(fitted);
    fittedRef.current = fitted;
    const displaySize =
        fitted.width > 0 && fitted.height > 0
            ? fitted
            : { width: viewport.width, height: viewport.height };
    const name = attachment.name ?? translate("conversation.attachmentName");
    const size = formatFileSize(attachment.sizeBytes);
    const caption = size === "" ? name : `${name} · ${size}`;
    const authorLine = timeLabel === "" ? authorName : `${authorName} · ${timeLabel}`;
    const failed = !validId || source.status === "error" || manualError;
    const ready = !failed && source.status === "ready" && source.url !== null;
    const loading = !failed && (!ready || !loaded);
    const imageSource =
        source.url === null
            ? null
            : {
                  uri: source.url,
                  ...(source.headers === undefined ? {} : { headers: source.headers }),
              };
    const showDownload = Platform.OS === "web";

    const readTransform = useCallback(
        (): ViewerTransform => ({
            scale: scaleRef.current,
            translation: { x: translateXRef.current, y: translateYRef.current },
        }),
        [],
    );

    const assignScale = useCallback(
        (value: number) => {
            scaleRef.current = value;
            scale.value = value;
        },
        [scale],
    );

    const assignTransfer = useCallback(
        (x: number, y: number) => {
            translateXRef.current = x;
            translateYRef.current = y;
            translateX.value = x;
            translateY.value = y;
        },
        [translateX, translateY],
    );

    const assignDrag = useCallback(
        (value: number) => {
            dragYRef.current = value;
            dragY.value = value;
        },
        [dragY],
    );

    const cancelAnimations = useCallback(() => {
        cancelAnimation(scale);
        cancelAnimation(translateX);
        cancelAnimation(translateY);
        cancelAnimation(dragY);
    }, [dragY, scale, translateX, translateY]);

    const applyTransform = useCallback(
        (next: ViewerTransform, animated: boolean) => {
            if (!animated || reducedMotionRef.current) {
                cancelAnimations();
                assignScale(next.scale);
                assignTransfer(next.translation.x, next.translation.y);
                return;
            }
            scaleRef.current = next.scale;
            translateXRef.current = next.translation.x;
            translateYRef.current = next.translation.y;
            const config = { duration: 180 };
            scale.value = withTiming(next.scale, config);
            translateX.value = withTiming(next.translation.x, config);
            translateY.value = withTiming(next.translation.y, config);
        },
        [assignScale, assignTransfer, cancelAnimations, scale, translateX, translateY],
    );

    const resetDrag = useCallback(
        (animated: boolean) => {
            if (!animated || reducedMotionRef.current) {
                cancelAnimation(dragY);
                assignDrag(0);
                return;
            }
            dragYRef.current = 0;
            dragY.value = withTiming(0, { duration: 180 });
        },
        [assignDrag, cancelAnimation, dragY],
    );

    const resetView = useCallback(
        (animated: boolean) => {
            cancelAnimation(dragY);
            assignDrag(0);
            applyTransform({ scale: 1, translation: { x: 0, y: 0 } }, animated);
        },
        [applyTransform, assignDrag, cancelAnimation, dragY],
    );

    const retry = useCallback(() => {
        setManualError(false);
        setLoaded(false);
        setAttempt((value) => value + 1);
        setDimensions(getCachedImageSize(attachment.id));
        resetView(false);
        if (validId) source.retry();
    }, [attachment.id, resetView, source, validId]);

    const handleLoad = useCallback(
        (event: unknown) => {
            const next = dimensionsFromLoadEvent(event);
            if (next !== null) {
                setDimensions(next);
                cacheImageSize(attachment.id, next);
                setLoaded(true);
                return;
            }
            setLoaded(true);
            if (Platform.OS === "web" && source.url !== null) {
                Image.getSize(
                    source.url,
                    (width, height) => {
                        if (width <= 0 || height <= 0) return;
                        const measured = { width, height };
                        setDimensions(measured);
                        cacheImageSize(attachment.id, measured);
                    },
                    () => undefined,
                );
            }
        },
        [attachment.id, source.url],
    );

    const download = useCallback(async () => {
        if (downloading || failed) return;
        setDownloading(true);
        try {
            await downloadAttachmentSource({
                orgId,
                conversationId,
                attachmentId: attachment.id,
                name,
                source,
            });
        } catch {
            setManualError(true);
        } finally {
            setDownloading(false);
        }
    }, [attachment.id, conversationId, downloading, failed, name, orgId, source]);

    useEffect(() => {
        const previous = rotationRef.current;
        if (previous.width === viewport.width && previous.height === viewport.height) return;
        rotationRef.current = { width: viewport.width, height: viewport.height };
        const next = rotationTransform(dimensions ?? { width: 0, height: 0 }, viewport);
        cancelAnimations();
        assignDrag(0);
        assignScale(next.transform.scale);
        assignTransfer(next.transform.translation.x, next.transform.translation.y);
    }, [
        assignDrag,
        assignScale,
        assignTransfer,
        cancelAnimations,
        dimensions,
        viewport.height,
        viewport.width,
    ]);

    useEffect(() => {
        if (Platform.OS !== "web") return undefined;
        const doc = webDocument();
        if (doc === null) return undefined;
        const onKeyDown = (event: WebKeyEvent) => {
            if (event.key !== "Escape") return;
            event.preventDefault?.();
            event.stopPropagation?.();
            onCloseRef.current();
        };
        doc.addEventListener("keydown", onKeyDown, true);
        return () => doc.removeEventListener("keydown", onKeyDown, true);
    }, []);

    const stageNodeRef = useRef<WebElement | null>(null);
    const setStageRef = useCallback((node: unknown) => {
        stageNodeRef.current = (node as WebElement | null) ?? null;
    }, []);

    const zoomWithWheel = useCallback(
        (deltaY: number, focal: Point) => {
            const current = readTransform();
            const factor = deltaY < 0 ? 1.15 : 1 / 1.15;
            const nextScale = clampScale(current.scale * factor);
            if (nextScale === current.scale) return;
            const next = zoomAt({
                scale: current.scale,
                translation: current.translation,
                nextScale,
                focal,
                viewport: viewportRef.current,
                content: fittedRef.current,
            });
            cancelAnimations();
            assignScale(next.scale);
            assignTransfer(next.translation.x, next.translation.y);
        },
        [assignScale, assignTransfer, cancelAnimations, readTransform],
    );

    useEffect(() => {
        if (Platform.OS !== "web") return undefined;
        const element = stageNodeRef.current;
        if (element === null || typeof element.addEventListener !== "function") return undefined;
        const onWheel = (event: WebWheelEvent) => {
            event.preventDefault?.();
            if (event.deltaY === 0) return;
            const rect = element.getBoundingClientRect?.();
            const focal: Point =
                rect === undefined
                    ? {
                          x: viewportRef.current.width / 2,
                          y: viewportRef.current.height / 2,
                      }
                    : {
                          x: event.clientX - rect.left,
                          y: event.clientY - rect.top,
                      };
            zoomWithWheel(event.deltaY, focal);
        };
        element.addEventListener("wheel", onWheel, { passive: false });
        return () => element.removeEventListener("wheel", onWheel);
    }, [zoomWithWheel]);

    const imageStyle = useAnimatedStyle(() => ({
        transform: [
            { translateX: translateX.value },
            { translateY: translateY.value + dragY.value },
            { scale: scale.value },
        ],
    }));

    const panStart = useRef({ scale: 1, x: 0, y: 0 });
    const dragging = useRef(false);
    const multiTouch = useRef(false);

    const pinchGesture = usePinchGesture({
        runOnJS: true,
        onBegin: () => {
            cancelAnimations();
        },
        onUpdate: (event) => {
            const current = readTransform();
            const next = pinchStepTransform({
                scale: current.scale,
                translation: current.translation,
                scaleChange: event.scaleChange,
                focal: { x: event.focalX, y: event.focalY },
                viewport: viewportRef.current,
                content: fittedRef.current,
            });
            assignScale(next.scale);
            assignTransfer(next.translation.x, next.translation.y);
        },
    });

    const panGesture = usePanGesture({
        runOnJS: true,
        maxPointers: 1,
        onBegin: () => {
            cancelAnimations();
            const current = readTransform();
            panStart.current = {
                scale: current.scale,
                x: current.translation.x,
                y: current.translation.y,
            };
            dragging.current = current.scale <= 1.01;
        },
        onUpdate: (event) => {
            if (dragging.current) {
                assignDrag(dragOffset(event.translationY));
                return;
            }
            const start = panStart.current;
            const next = clampTranslation(
                {
                    x: start.x + event.translationX,
                    y: start.y + event.translationY,
                },
                scaleRef.current,
                viewportRef.current,
                fittedRef.current,
            );
            assignTransfer(next.x, next.y);
        },
        onFinalize: () => {
            if (!dragging.current) return;
            dragging.current = false;
            if (shouldCloseFromDrag(dragYRef.current)) {
                resetDrag(false);
                onCloseRef.current();
                return;
            }
            resetDrag(true);
        },
    });

    const noteTapTouch = (event: GestureTouchEvent) => {
        if (event.numberOfTouches > 1 || event.allTouches.length > 1) {
            multiTouch.current = true;
        }
    };

    const doubleTapGesture = useTapGesture({
        runOnJS: true,
        numberOfTaps: 2,
        maxDelay: 250,
        maxDistance: 10,
        onBegin: () => {
            multiTouch.current = false;
        },
        onTouchesDown: noteTapTouch,
        onDeactivate: (event) => {
            if (multiTouch.current) return;
            const current = readTransform();
            const next = doubleTapTransform({
                scale: current.scale,
                translation: current.translation,
                focal: { x: event.x, y: event.y },
                viewport: viewportRef.current,
                content: fittedRef.current,
            });
            applyTransform(next, true);
        },
    });

    const singleTapGesture = useTapGesture({
        runOnJS: true,
        numberOfTaps: 1,
        maxDelay: 250,
        maxDistance: 10,
        onBegin: () => {
            multiTouch.current = false;
        },
        onTouchesDown: noteTapTouch,
        onDeactivate: () => {
            if (multiTouch.current) return;
            setControlsVisible((visible) => !visible);
        },
    });

    const tapGesture = useExclusiveGestures(doubleTapGesture, singleTapGesture);
    const composedGesture = useSimultaneousGestures(pinchGesture, panGesture, tapGesture);

    const controlStyle = useMemo<StyleProp<ViewStyle>>(
        () => ({
            width: CONTROL_SIZE,
            height: CONTROL_SIZE,
            alignItems: "center",
            justifyContent: "center",
            borderRadius: radii.avatarSm,
        }),
        [],
    );

    return (
        <View
            testID="image-viewer"
            ref={source.targetRef}
            role="dialog"
            aria-modal
            accessibilityViewIsModal
            accessibilityLabel={translate("conversation.files.imagePreviewDialog", { name })}
            style={{ flex: 1, backgroundColor: darkTokens.pophRailBg }}
        >
            <GestureDetector gesture={composedGesture}>
                <View
                    ref={setStageRef}
                    testID="image-viewer-stage"
                    style={{
                        flex: 1,
                        alignItems: "center",
                        justifyContent: "center",
                        overflow: "hidden",
                    }}
                >
                    <Animated.View
                        testID="image-viewer-frame"
                        style={[
                            {
                                width: displaySize.width,
                                height: displaySize.height,
                                alignItems: "center",
                                justifyContent: "center",
                            },
                            imageStyle,
                        ]}
                    >
                        {ready && imageSource !== null ? (
                            <Image
                                key={`${attachment.id}-${attempt}`}
                                testID="image-viewer-image"
                                accessibilityLabel={name}
                                source={imageSource}
                                resizeMode="contain"
                                onLoad={handleLoad}
                                onError={() => setManualError(true)}
                                style={{
                                    width: displaySize.width,
                                    height: displaySize.height,
                                }}
                            />
                        ) : null}
                    </Animated.View>
                </View>
            </GestureDetector>
            {loading ? (
                <View
                    testID="image-viewer-loading"
                    accessible
                    accessibilityLabel={translate("conversation.files.imageLoading", { name })}
                    accessibilityState={{ busy: true }}
                    pointerEvents="none"
                    style={{
                        position: "absolute",
                        top: 0,
                        right: 0,
                        bottom: 0,
                        left: 0,
                        alignItems: "center",
                        justifyContent: "center",
                    }}
                >
                    <ActivityIndicator size="large" color={darkTokens.popTextPrimary} />
                </View>
            ) : null}
            {failed ? (
                <View
                    testID="image-viewer-error"
                    role="alert"
                    style={{
                        position: "absolute",
                        top: 0,
                        right: 0,
                        bottom: 0,
                        left: 0,
                        alignItems: "center",
                        justifyContent: "center",
                        gap: spacing.lg,
                        paddingHorizontal: spacing.xl,
                    }}
                >
                    <AppText
                        variant="bodyMd"
                        align="center"
                        style={{ color: darkTokens.popDanger }}
                    >
                        {translate("conversation.imageLoadError")}
                    </AppText>
                    <Pressable
                        testID="image-viewer-retry"
                        accessibilityRole="button"
                        onPress={retry}
                        style={({ pressed }) => ({
                            minHeight: CONTROL_SIZE,
                            paddingHorizontal: spacing.xl,
                            alignItems: "center",
                            justifyContent: "center",
                            borderRadius: radii.button,
                            backgroundColor: pressed
                                ? darkTokens.popSurfaceHover
                                : darkTokens.popSurfaceRaised,
                        })}
                    >
                        <AppText
                            variant="labelMd"
                            style={{ color: darkTokens.popTextPrimary }}
                        >
                            {translate("conversation.imageRetry")}
                        </AppText>
                    </Pressable>
                </View>
            ) : null}
            {controlsVisible ? (
                <>
                    <View
                        testID="image-viewer-topbar"
                        pointerEvents="box-none"
                        style={{
                            position: "absolute",
                            top: 0,
                            left: 0,
                            right: 0,
                            flexDirection: "row",
                            alignItems: "center",
                            gap: spacing.md,
                            paddingTop: insets.top + spacing.md,
                            paddingLeft: insets.left + spacing.md,
                            paddingRight: insets.right + spacing.md,
                        }}
                    >
                        <Pressable
                            testID="image-viewer-close"
                            accessibilityRole="button"
                            accessibilityLabel={translate("conversation.imageViewerClose")}
                            onPress={onCloseRef.current}
                            style={({ pressed }) => [
                                controlStyle,
                                pressed ? { backgroundColor: darkTokens.pophRailHover } : null,
                            ]}
                        >
                            <IconClose size={20} color={darkTokens.popTextPrimary} />
                        </Pressable>
                        <AppText
                            testID="image-viewer-author"
                            variant="labelMd"
                            numberOfLines={1}
                            style={{
                                flex: 1,
                                minWidth: 0,
                                color: darkTokens.popTextPrimary,
                            }}
                        >
                            {authorLine}
                        </AppText>
                        {showDownload ? (
                            <Pressable
                                testID="image-viewer-download"
                                accessibilityRole="button"
                                accessibilityLabel={translate("conversation.downloadAttachment")}
                                disabled={downloading || failed}
                                onPress={() => void download()}
                                style={({ pressed }) => [
                                    controlStyle,
                                    pressed ? { backgroundColor: darkTokens.pophRailHover } : null,
                                    downloading || failed ? { opacity: 0.4 } : null,
                                ]}
                            >
                                {downloading ? (
                                    <ActivityIndicator
                                        size="small"
                                        color={darkTokens.popTextPrimary}
                                    />
                                ) : (
                                    <IconDownload size={20} color={darkTokens.popTextPrimary} />
                                )}
                            </Pressable>
                        ) : null}
                    </View>
                    <View
                        testID="image-viewer-footer"
                        pointerEvents="none"
                        style={{
                            position: "absolute",
                            left: 0,
                            right: 0,
                            bottom: 0,
                            paddingBottom: insets.bottom + spacing.md,
                            paddingLeft: insets.left + spacing.lg,
                            paddingRight: insets.right + spacing.lg,
                        }}
                    >
                        <AppText
                            testID="image-viewer-caption"
                            variant="bodySm"
                            numberOfLines={1}
                            style={{ color: darkTokens.popTextSecondary }}
                        >
                            {caption}
                        </AppText>
                    </View>
                </>
            ) : null}
        </View>
    );
}

export function ImageViewer(props: ImageViewerProps) {
    if (!props.visible) return null;
    return (
        <Modal
            visible={props.visible}
            animationType="fade"
            statusBarTranslucent
            onRequestClose={props.onClose}
        >
            {Platform.OS === "web" ? (
                <GestureHandlerRootView
                    testID="image-viewer-root"
                    style={{ flex: 1, backgroundColor: darkTokens.pophRailBg }}
                >
                    <ViewerWindow {...props} />
                </GestureHandlerRootView>
            ) : (
                <NativeViewerInsets>
                    <GestureHandlerRootView
                        testID="image-viewer-root"
                        style={{ flex: 1, backgroundColor: darkTokens.pophRailBg }}
                    >
                        <ViewerWindow {...props} />
                    </GestureHandlerRootView>
                </NativeViewerInsets>
            )}
        </Modal>
    );
}
