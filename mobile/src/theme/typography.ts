import type { TextStyle } from "react-native";

export const fontFamilies = {
    sansRegular: "IBMPlexSans_400Regular",
    sansSemibold: "IBMPlexSans_600SemiBold",
    sansBold: "IBMPlexSans_700Bold",
    monoRegular: "IBMPlexMono_400Regular",
} as const;

export const typography = {
    displaySm: {
        fontFamily: fontFamilies.sansSemibold,
        fontSize: 24,
        lineHeight: 26,
        letterSpacing: -0.6,
        fontWeight: "600",
    },
    titleSm: {
        fontFamily: fontFamilies.sansSemibold,
        fontSize: 15,
        lineHeight: 20,
        letterSpacing: -0.3,
        fontWeight: "600",
    },
    titleMd: {
        fontFamily: fontFamilies.sansSemibold,
        fontSize: 18,
        lineHeight: 21,
        letterSpacing: -0.36,
        fontWeight: "600",
    },
    bodyMd: {
        fontFamily: fontFamilies.sansRegular,
        fontSize: 13,
        lineHeight: 19,
        letterSpacing: 0,
        fontWeight: "400",
    },
    bodySm: {
        fontFamily: fontFamilies.sansRegular,
        fontSize: 12,
        lineHeight: 17,
        letterSpacing: 0,
        fontWeight: "400",
    },
    labelMd: {
        fontFamily: fontFamilies.sansSemibold,
        fontSize: 13,
        lineHeight: 13,
        letterSpacing: 0.13,
        fontWeight: "600",
    },
    labelCaps: {
        fontFamily: fontFamilies.sansBold,
        fontSize: 10,
        lineHeight: 10,
        letterSpacing: 0.55,
        fontWeight: "700",
    },
    eyebrow: {
        fontFamily: fontFamilies.sansBold,
        fontSize: 11,
        lineHeight: 13,
        letterSpacing: 1.21,
        fontWeight: "700",
    },
    monoBody: {
        fontFamily: fontFamilies.monoRegular,
        fontSize: 13,
        lineHeight: 19,
        letterSpacing: 0,
        fontWeight: "400",
    },
} as const satisfies Record<string, TextStyle>;

export type Typography = typeof typography;
