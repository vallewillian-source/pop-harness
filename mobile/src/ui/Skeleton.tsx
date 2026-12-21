import { useEffect, useRef } from "react";
import {
    Animated,
    View,
    type DimensionValue,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, spacing, useTheme, type Radii } from "../theme";
import { useReducedMotion } from "./useReducedMotion";

export type SkeletonProps = {
    width?: DimensionValue;
    height?: DimensionValue;
    radius?: keyof Radii | number;
    lines?: number;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function Skeleton({
    width = "100%",
    height = 14,
    radius = "avatarSm",
    lines = 1,
    testID,
    style,
}: SkeletonProps) {
    const { tokens } = useTheme();
    const reducedMotion = useReducedMotion();
    const opacity = useRef(new Animated.Value(1)).current;
    const borderRadius = typeof radius === "number" ? radius : radii[radius];

    useEffect(() => {
        if (reducedMotion) {
            opacity.setValue(1);
            return undefined;
        }
        const loop = Animated.loop(
            Animated.sequence([
                Animated.timing(opacity, {
                    toValue: 0.55,
                    duration: 700,
                    useNativeDriver: true,
                }),
                Animated.timing(opacity, {
                    toValue: 1,
                    duration: 700,
                    useNativeDriver: true,
                }),
            ]),
        );
        loop.start();
        return () => {
            loop.stop();
        };
    }, [opacity, reducedMotion]);

    const blockStyle = {
        backgroundColor: tokens.popSurfaceHover,
        borderRadius,
        opacity,
    };

    if (lines <= 1) {
        return (
            <Animated.View
                testID={testID}
                accessibilityElementsHidden
                importantForAccessibility="no-hide-descendants"
                aria-hidden
                style={[
                    blockStyle,
                    {
                        width,
                        height,
                    },
                    style,
                ]}
            />
        );
    }

    return (
        <View
            testID={testID}
            accessibilityElementsHidden
            importantForAccessibility="no-hide-descendants"
            aria-hidden
            style={[{ gap: spacing.md }, style]}
        >
            {Array.from({ length: lines }, (_, index) => {
                const isLast = index === lines - 1;
                const lineWidth: DimensionValue = isLast
                    ? typeof width === "number"
                        ? Math.round(width * 0.62)
                        : "62%"
                    : width;
                return (
                    <Animated.View
                        key={index}
                        testID={testID === undefined ? undefined : `${testID}-line-${index}`}
                        style={[
                            blockStyle,
                            {
                                width: lineWidth,
                                height,
                            },
                        ]}
                    />
                );
            })}
        </View>
    );
}
