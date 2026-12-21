import { useEffect, useState } from "react";
import {
    Image,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { radii, useTheme } from "../theme";
import { AppText } from "./AppText";

export type AvatarImageSource = {
    uri: string;
    headers?: Record<string, string>;
};

export type AvatarStatus = "active" | "inactive";

export type AvatarProps = {
    name: string;
    imageSource?: AvatarImageSource | null;
    size?: number;
    ringColor?: string;
    status?: AvatarStatus;
    accessibilityLabel?: string;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function initialsFrom(name: string): string {
    const words = name.trim().split(/\s+/).filter(Boolean);
    if (words.length === 0) return "?";
    if (words.length === 1) return words[0].slice(0, 1).toUpperCase();
    return `${words[0].slice(0, 1)}${words[words.length - 1].slice(0, 1)}`.toUpperCase();
}

export function Avatar({
    name,
    imageSource,
    size = 36,
    ringColor,
    status,
    accessibilityLabel,
    testID,
    style,
}: AvatarProps) {
    const { tokens, fontFamilies } = useTheme();
    const [failed, setFailed] = useState(false);

    useEffect(() => {
        setFailed(false);
    }, [imageSource?.uri]);

    const showImage =
        imageSource !== undefined &&
        imageSource !== null &&
        imageSource.uri !== "" &&
        !failed;
    const innerSize = Math.max(0, size - 8);
    const outerRadius = size <= 28 ? radii.avatarSm : radii.avatar;
    const innerRadius = size <= 28 ? radii.chip : radii.control;
    const initialsSize = size >= 40 ? 15 : 12;

    return (
        <View
            testID={testID}
            accessible
            accessibilityRole="image"
            accessibilityLabel={accessibilityLabel ?? (name.trim() === "" ? "?" : name)}
            style={[
                {
                    width: size,
                    height: size,
                    borderWidth: 2,
                    borderColor: ringColor ?? tokens.popLineStrong,
                    borderRadius: outerRadius,
                    padding: 2,
                    backgroundColor: tokens.popSurface,
                    position: "relative",
                    alignItems: "center",
                    justifyContent: "center",
                },
                style,
            ]}
        >
            <View
                style={{
                    width: innerSize,
                    height: innerSize,
                    overflow: "hidden",
                    alignItems: "center",
                    justifyContent: "center",
                    borderRadius: innerRadius,
                    backgroundColor: tokens.popSurfaceHover,
                }}
            >
                {showImage ? (
                    <Image
                        testID={testID === undefined ? undefined : `${testID}-image`}
                        source={{
                            uri: imageSource.uri,
                            ...(imageSource.headers === undefined
                                ? {}
                                : { headers: imageSource.headers }),
                        }}
                        resizeMode="cover"
                        onError={() => setFailed(true)}
                        style={{ width: innerSize, height: innerSize }}
                    />
                ) : (
                    <AppText
                        variant="labelMd"
                        style={{
                            color: tokens.popTextSecondary,
                            fontFamily: fontFamilies.sansBold,
                            fontSize: initialsSize,
                            lineHeight: initialsSize + 2,
                            letterSpacing: 0.24,
                        }}
                    >
                        {initialsFrom(name)}
                    </AppText>
                )}
            </View>
            {status === undefined ? null : (
                <View
                    testID={testID === undefined ? undefined : `${testID}-status`}
                    style={{
                        position: "absolute",
                        right: -2,
                        bottom: -2,
                        width: 10,
                        height: 10,
                        borderRadius: radii.full,
                        borderWidth: 2,
                        borderColor: tokens.popSurface,
                        backgroundColor:
                            status === "active" ? tokens.popSuccess : tokens.popDanger,
                    }}
                />
            )}
        </View>
    );
}
