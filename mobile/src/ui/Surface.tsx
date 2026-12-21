import type { ReactNode } from "react";
import { View, type StyleProp, type ViewStyle } from "react-native";
import { spacing, useTheme, type Radii, type Spacing, type ThemeTokens } from "../theme";

export type SurfaceTone =
    | "canvas"
    | "panel"
    | "card"
    | "raised"
    | "glass"
    | "info"
    | "danger"
    | "success"
    | "warn";

export type SurfaceProps = {
    tone?: SurfaceTone;
    rounded?: keyof Radii | "none";
    padding?: keyof Spacing | "none" | number;
    bordered?: boolean;
    children?: ReactNode;
    style?: StyleProp<ViewStyle>;
    testID?: string;
    accessibilityLabel?: string;
};

export function surfaceColor(tone: SurfaceTone, tokens: ThemeTokens): string {
    switch (tone) {
        case "canvas":
            return tokens.popBg;
        case "panel":
            return tokens.popSurfacePanel;
        case "card":
            return tokens.popSurfaceCard;
        case "raised":
            return tokens.popSurfaceRaised;
        case "glass":
            return tokens.popSurfaceGlass;
        case "info":
            return tokens.popInfoSoft;
        case "danger":
            return tokens.popDangerSoft;
        case "success":
            return tokens.popSuccessSoft;
        case "warn":
            return tokens.popWarnSoft;
    }
}

export function Surface({
    tone = "panel",
    rounded = "card",
    padding = "none",
    bordered = false,
    children,
    style,
    testID,
    accessibilityLabel,
}: SurfaceProps) {
    const { tokens, radii } = useTheme();
    const resolvedPadding =
        padding === "none" ? 0 : typeof padding === "number" ? padding : spacing[padding];
    return (
        <View
            testID={testID}
            accessibilityLabel={accessibilityLabel}
            style={[
                {
                    backgroundColor: surfaceColor(tone, tokens),
                    borderRadius: rounded === "none" ? 0 : radii[rounded],
                    padding: resolvedPadding,
                    borderWidth: bordered ? 1 : 0,
                    borderColor: bordered ? tokens.popLine : undefined,
                },
                style,
            ]}
        >
            {children}
        </View>
    );
}
