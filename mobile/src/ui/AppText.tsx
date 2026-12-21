import type { ReactNode } from "react";
import {
    Text,
    type StyleProp,
    type TextProps,
    type TextStyle,
} from "react-native";
import { useTheme, type ThemeTokens, type Typography } from "../theme";

export type AppTextVariant = keyof Typography;

export type AppTextTone =
    | "primary"
    | "secondary"
    | "muted"
    | "mutedCard"
    | "accent"
    | "accentInk"
    | "onAccent"
    | "onIdentity"
    | "danger"
    | "success"
    | "successCard"
    | "info"
    | "warning";

export type AppTextProps = Omit<TextProps, "style"> & {
    children?: ReactNode;
    variant?: AppTextVariant;
    tone?: AppTextTone;
    align?: "left" | "center" | "right";
    uppercase?: boolean;
    style?: StyleProp<TextStyle>;
};

export function toneColor(tone: AppTextTone, tokens: ThemeTokens): string {
    switch (tone) {
        case "primary":
            return tokens.popTextPrimary;
        case "secondary":
            return tokens.popTextSecondary;
        case "muted":
            return tokens.popTextMuted;
        case "mutedCard":
            return tokens.popTextMutedCard;
        case "accent":
            return tokens.popAccent;
        case "accentInk":
            return tokens.pophAccentInk;
        case "onAccent":
            return tokens.popAccentText;
        case "onIdentity":
            return tokens.popOnIdentity;
        case "danger":
            return tokens.popDanger;
        case "success":
            return tokens.popSuccess;
        case "successCard":
            return tokens.popSuccessTextCard;
        case "info":
            return tokens.popInfoStrong;
        case "warning":
            return tokens.popWarnText;
    }
}

export function AppText({
    children,
    variant = "bodyMd",
    tone = "primary",
    align,
    uppercase,
    style,
    ...rest
}: AppTextProps) {
    const { tokens, typography } = useTheme();
    const caps = uppercase ?? (variant === "labelCaps" || variant === "eyebrow");
    return (
        <Text
            {...rest}
            style={[
                typography[variant],
                { color: toneColor(tone, tokens) },
                align === undefined ? null : { textAlign: align },
                caps ? { textTransform: "uppercase" } : null,
                style,
            ]}
        >
            {children}
        </Text>
    );
}
