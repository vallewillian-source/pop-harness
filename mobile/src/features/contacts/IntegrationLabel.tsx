import { View } from "react-native";
import Svg, { Path } from "react-native-svg";
import type { contactOrigin } from "@console/contacts/contactOrigin";
import { IconMessage } from "../../icons";
import { spacing, useTheme } from "../../theme";
import { AppText } from "../../ui";

export type IntegrationLabelProps = {
    origin: ReturnType<typeof contactOrigin>;
    testID?: string;
};

export function IntegrationLabel({ origin, testID }: IntegrationLabelProps) {
    const { tokens, mode } = useTheme();
    const whatsapp = origin.icon === "whatsapp";
    const color = mode === "light"
        ? whatsapp ? tokens.popSuccessTextCard : tokens.popTextMutedCard
        : whatsapp ? tokens.popSuccess : tokens.popTextMuted;
    return (
        <View style={{ flexDirection: "row", alignItems: "center", gap: spacing.sm }}>
            <View aria-hidden importantForAccessibility="no-hide-descendants">
                {whatsapp ? (
                    <Svg width={18} height={18} viewBox="0 0 24 24" fill="none">
                        <Path
                            d="M7 20.2 2.5 21.5 3.8 17A9.5 9.5 0 1 1 7 20.2Z"
                            stroke={color}
                            strokeWidth={1.8}
                            strokeLinejoin="round"
                        />
                        <Path
                            d="M8 6.8q.9-.5 1.4.4l1 2.3q.2.5-.9 1.6a8 8 0 0 0 3.6 3.4l1.2-1.4q.3-.3.8-.1l2.2 1.1q.6.3.2 1.5-1 2.3-4 1.2-4.3-1.6-6.4-6Q6 8.4 8 6.8Z"
                            fill={color}
                        />
                    </Svg>
                ) : <IconMessage size={18} color={color} />}
            </View>
            <AppText testID={testID} variant="titleSm" style={{ color, flexShrink: 1 }}>
                {origin.text}
            </AppText>
        </View>
    );
}
