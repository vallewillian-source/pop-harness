jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

const mockReducedMotion = { current: false };

jest.mock("../../../ui/useReducedMotion", () => ({
    useReducedMotion: () => mockReducedMotion.current,
}));

import "../../../ui/testMocks";
import { act, render, screen } from "@testing-library/react-native";
import { Animated, Platform, View, type GestureResponderEvent } from "react-native";
import * as Haptics from "expo-haptics";
import { setLocale } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { positiveBorderWidths } from "../../../ui/testStyles";
import {
    hasActivePress,
    isSwipeArmed,
    LONG_PRESS_MS,
    pointerSourceOf,
    SWIPE_ARMED_PX,
    SWIPE_LEFT_EDGE_PX,
    SWIPE_MAX_PX,
    SWIPE_RETURN_MS,
    SWIPE_START_PX,
    SWIPE_VERTICAL_CANCEL_PX,
    swipeArrowProgress,
    swipeMoveDecision,
    swipeOffset,
    swipeStartAllowed,
    SwipeToReply,
    useSwipeBlock,
    type SwipeBlockHandle,
} from "./SwipeToReply";

const impactAsync = Haptics.impactAsync as jest.Mock;

type EventOptions = {
    type?: string;
    touches?: boolean;
};

function gestureEvent(
    pageX: number,
    pageY: number,
    options: EventOptions = {},
): GestureResponderEvent {
    const point = {
        pageX,
        pageY,
        identifier: 1,
        target: 1,
        timestamp: 1,
        force: 0,
        locationX: pageX,
        locationY: pageY,
    };
    const nativeEvent: Record<string, unknown> = {
        pageX,
        pageY,
        touches: options.touches === false ? [] : [point],
        changedTouches: [point],
    };
    if (options.type !== undefined) nativeEvent.type = options.type;
    return { nativeEvent } as unknown as GestureResponderEvent;
}

function renderSwipe(
    options: {
        enabled?: boolean;
        onReply?: () => void;
        onLongPress?: () => void;
        alignRight?: boolean;
    } = {},
) {
    return render(
        <ThemeProvider>
            <SwipeToReply
                testID="swipe"
                enabled={options.enabled ?? true}
                onReply={options.onReply}
                onLongPress={options.onLongPress}
                alignRight={options.alignRight}
            >
                <View testID="child" />
            </SwipeToReply>
        </ThemeProvider>,
    );
}

function handlers() {
    return screen.getByTestId("swipe").props;
}

let timingSpy: jest.SpyInstance;

beforeEach(() => {
    setLocale("en-US");
    mockReducedMotion.current = false;
    impactAsync.mockClear();
    timingSpy = jest.spyOn(Animated, "timing").mockImplementation(
        () =>
            ({
                start: (callback?: (result: { finished: boolean }) => void) =>
                    callback?.({ finished: true }),
                stop: jest.fn(),
                reset: jest.fn(),
            }) as unknown as Animated.CompositeAnimation,
    );
});

afterEach(() => {
    timingSpy.mockRestore();
    jest.useRealTimers();
});

describe("swipe thresholds", () => {
    it("uses 12 px to start, 10 px to cancel vertically, 56 px to arm and 72 px max", () => {
        expect(SWIPE_START_PX).toBe(12);
        expect(SWIPE_VERTICAL_CANCEL_PX).toBe(10);
        expect(SWIPE_ARMED_PX).toBe(56);
        expect(SWIPE_MAX_PX).toBe(72);
        expect(SWIPE_RETURN_MS).toBe(180);
        expect(swipeMoveDecision(12, 0)).toBe("wait");
        expect(swipeMoveDecision(13, 0)).toBe("start");
        expect(swipeMoveDecision(13, 10)).toBe("start");
        expect(swipeMoveDecision(13, 11)).toBe("cancel");
        expect(swipeMoveDecision(40, -11)).toBe("cancel");
        expect(swipeOffset(0)).toBe(0);
        expect(swipeOffset(12)).toBe(0);
        expect(swipeOffset(13)).toBe(1);
        expect(swipeOffset(68)).toBe(SWIPE_ARMED_PX);
        expect(swipeOffset(200)).toBe(SWIPE_MAX_PX);
        expect(isSwipeArmed(55)).toBe(false);
        expect(isSwipeArmed(56)).toBe(true);
        expect(swipeArrowProgress(0)).toEqual({ opacity: 0, scale: 0.6 });
        expect(swipeArrowProgress(SWIPE_ARMED_PX).opacity).toBe(1);
        expect(swipeArrowProgress(SWIPE_MAX_PX).scale).toBe(1);
    });

    it("blocks the left 24 px edge and non-touch pointers on web", () => {
        expect(SWIPE_LEFT_EDGE_PX).toBe(24);
        expect(swipeStartAllowed({ platform: "android", startX: 23, source: "touch" })).toBe(false);
        expect(swipeStartAllowed({ platform: "android", startX: 24, source: "touch" })).toBe(true);
        expect(swipeStartAllowed({ platform: "web", startX: 100, source: "touch" })).toBe(true);
        expect(swipeStartAllowed({ platform: "web", startX: 100, source: "mouse" })).toBe(false);
        expect(swipeStartAllowed({ platform: "web", startX: 100, source: "other" })).toBe(false);
        expect(
            pointerSourceOf(gestureEvent(100, 100, { type: "touchstart" }), "web"),
        ).toBe("touch");
        expect(pointerSourceOf(gestureEvent(100, 100, { type: "mousedown" }), "web")).toBe(
            "mouse",
        );
        expect(pointerSourceOf(gestureEvent(100, 100, { type: "mousedown" }), "android")).toBe(
            "touch",
        );
    });
});

describe("SwipeToReply", () => {
    it("follows the finger up to 72 px, arms at 56 px with haptics and replies on release", async () => {
        const onReply = jest.fn();
        await renderSwipe({ onReply });
        expect(screen.getByTestId("child")).toBeTruthy();
        expect(screen.getByTestId("swipe-arrow")).toBeTruthy();
        expect(positiveBorderWidths(screen.getByTestId("swipe").props.style)).toEqual([]);
        expect(positiveBorderWidths(screen.getByTestId("swipe-arrow").props.style)).toEqual([]);
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            expect(handlers().onMoveShouldSetResponder(gestureEvent(110, 400))).toBe(false);
            expect(handlers().onMoveShouldSetResponder(gestureEvent(113, 400))).toBe(true);
            handlers().onResponderGrant();
            handlers().onResponderMove(gestureEvent(150, 400));
            expect(onReply).not.toHaveBeenCalled();
            handlers().onResponderMove(gestureEvent(168, 400));
        });
        expect(impactAsync).toHaveBeenCalledTimes(1);
        expect(
            screen.getByTestId("swipe-arrow").props.style,
        ).toMatchObject({ backgroundColor: "#f5a623" });
        await act(async () => {
            handlers().onResponderMove(gestureEvent(400, 400));
        });
        await act(async () => {
            handlers().onResponderRelease();
        });
        expect(onReply).toHaveBeenCalledTimes(1);
        expect(timingSpy).toHaveBeenCalledWith(
            expect.anything(),
            expect.objectContaining({ toValue: 0, duration: 180 }),
        );
    });

    it("returns in 180 ms without replying when released before 56 px", async () => {
        const onReply = jest.fn();
        await renderSwipe({ onReply });
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            handlers().onMoveShouldSetResponder(gestureEvent(140, 400));
            handlers().onResponderGrant();
            handlers().onResponderMove(gestureEvent(160, 400));
            handlers().onResponderRelease();
        });
        expect(onReply).not.toHaveBeenCalled();
        expect(impactAsync).not.toHaveBeenCalled();
        expect(timingSpy).toHaveBeenCalledWith(
            expect.anything(),
            expect.objectContaining({ toValue: 0, duration: 180 }),
        );
    });

    it("uses an instant return under reduced motion", async () => {
        mockReducedMotion.current = true;
        const onReply = jest.fn();
        await renderSwipe({ onReply });
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            handlers().onMoveShouldSetResponder(gestureEvent(130, 400));
            handlers().onResponderGrant();
            handlers().onResponderRelease();
        });
        expect(timingSpy).toHaveBeenCalledWith(
            expect.anything(),
            expect.objectContaining({ toValue: 0, duration: 0 }),
        );
    });

    it("gives up when the finger moves more than 10 px vertically", async () => {
        const onReply = jest.fn();
        await renderSwipe({ onReply });
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            expect(handlers().onMoveShouldSetResponder(gestureEvent(104, 411))).toBe(false);
            expect(handlers().onMoveShouldSetResponder(gestureEvent(200, 411))).toBe(false);
            handlers().onResponderRelease();
        });
        expect(onReply).not.toHaveBeenCalled();
        expect(timingSpy).not.toHaveBeenCalled();
    });

    it("does not start inside the left 24 px edge", async () => {
        const onReply = jest.fn();
        await renderSwipe({ onReply });
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(20, 400));
            expect(handlers().onMoveShouldSetResponder(gestureEvent(120, 400))).toBe(false);
        });
        expect(onReply).not.toHaveBeenCalled();
    });

    it("ignores mouse drags on the web", async () => {
        const original = Platform.OS;
        Object.defineProperty(Platform, "OS", { configurable: true, value: "web" });
        try {
            const onReply = jest.fn();
            await renderSwipe({ onReply });
            await act(async () => {
                handlers().onStartShouldSetResponderCapture(
                    gestureEvent(100, 400, { type: "mousedown" }),
                );
                expect(handlers().onMoveShouldSetResponder(gestureEvent(180, 400))).toBe(false);
            });
            expect(onReply).not.toHaveBeenCalled();
        } finally {
            Object.defineProperty(Platform, "OS", { configurable: true, value: original });
        }
    });

    it("is disabled and leaves no gesture when reply is unavailable", async () => {
        const onReply = jest.fn();
        await renderSwipe({ enabled: false, onReply });
        expect(handlers().onStartShouldSetResponderCapture).toBeUndefined();
        expect(handlers().onMoveShouldSetResponder).toBeUndefined();
    });

    it("blocks swipe and long press when a child claims the audio block context", async () => {
        const onReply = jest.fn();
        const onLongPress = jest.fn();
        let handle: SwipeBlockHandle | null = null;
        function BlockingChild() {
            const block = useSwipeBlock();
            handle = block;
            return <View testID="audio-child" />;
        }
        await render(
            <ThemeProvider>
                <SwipeToReply testID="swipe" enabled onReply={onReply} onLongPress={onLongPress}>
                    <BlockingChild />
                </SwipeToReply>
            </ThemeProvider>,
        );
        jest.useFakeTimers();
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            handle?.block();
            expect(handlers().onMoveShouldSetResponder(gestureEvent(200, 400))).toBe(false);
            jest.advanceTimersByTime(LONG_PRESS_MS + 10);
        });
        expect(onReply).not.toHaveBeenCalled();
        expect(onLongPress).not.toHaveBeenCalled();
    });
});

describe("SwipeToReply long press", () => {
    it("opens the sheet after 450 ms and cancels on release or vertical movement", async () => {
        jest.useFakeTimers();
        const onLongPress = jest.fn();
        await renderSwipe({ onLongPress });
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            jest.advanceTimersByTime(LONG_PRESS_MS - 1);
        });
        expect(onLongPress).not.toHaveBeenCalled();
        await act(async () => {
            jest.advanceTimersByTime(1);
        });
        expect(onLongPress).toHaveBeenCalledTimes(1);

        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            handlers().onTouchEnd();
            jest.advanceTimersByTime(LONG_PRESS_MS + 10);
        });
        expect(onLongPress).toHaveBeenCalledTimes(1);

        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            handlers().onMoveShouldSetResponder(gestureEvent(101, 420));
            jest.advanceTimersByTime(LONG_PRESS_MS + 10);
        });
        expect(onLongPress).toHaveBeenCalledTimes(1);
    });

    it("tracks an active press until pointer end or touch end", async () => {
        const view = await renderSwipe();
        expect(hasActivePress()).toBe(false);
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
        });
        expect(hasActivePress()).toBe(true);
        await act(async () => {
            (handlers() as Record<string, (() => void) | undefined>).onPointerUp?.();
        });
        expect(hasActivePress()).toBe(false);
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
        });
        expect(hasActivePress()).toBe(true);
        await act(async () => {
            handlers().onTouchEnd?.();
        });
        expect(hasActivePress()).toBe(false);
        await view.unmount();
    });

    it("clears the long press timer on pointer up, leave and cancel", async () => {
        jest.useFakeTimers();
        const onLongPress = jest.fn();
        await renderSwipe({ onLongPress });
        for (const name of ["onPointerUp", "onPointerLeave", "onPointerCancel"] as const) {
            await act(async () => {
                const props = handlers() as Record<string, (() => void) | undefined>;
                handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
                props[name]?.();
                jest.advanceTimersByTime(LONG_PRESS_MS + 10);
            });
            expect(onLongPress).not.toHaveBeenCalled();
        }
    });

    it("does not open the sheet after a completed swipe starts", async () => {
        jest.useFakeTimers();
        const onLongPress = jest.fn();
        const onReply = jest.fn();
        await renderSwipe({ onLongPress, onReply });
        await act(async () => {
            handlers().onStartShouldSetResponderCapture(gestureEvent(100, 400));
            handlers().onMoveShouldSetResponder(gestureEvent(140, 400));
            jest.advanceTimersByTime(LONG_PRESS_MS + 10);
        });
        expect(onLongPress).not.toHaveBeenCalled();
    });
});
