import { View } from "react-native";
import Svg, { Path } from "react-native-svg";
import type { contactOrigin } from "@console/contacts/contactOrigin";
import { IconMessage } from "../../icons";
import { useTheme } from "../../theme";

type Origin = ReturnType<typeof contactOrigin>;

export function useOriginColor(origin: Origin | null, card = false) {
    const { mode, tokens } = useTheme();
    if (card && mode === "light") {
        return origin?.lightCardColor === "pop/success-text-card" ? tokens.popSuccessTextCard : tokens.popTextMutedCard;
    }
    return origin?.color === "pop/success" ? tokens.popSuccess : tokens.popTextMuted;
}

export function ListOriginIcon({ origin, size, color }: { origin: Origin; size: number; color: string }) {
    return (
        <View aria-hidden importantForAccessibility="no-hide-descendants">
            {origin.icon === "whatsapp" ? (
                <Svg width={size} height={size} viewBox="0 0 24 24">
                    <Path d="M3 21l1.4-5A9.6 9.6 0 1 1 8 19.7Z" fill="none" stroke={color} strokeWidth={2} strokeLinejoin="round" />
                    <Path fill={color} d="M8 6.5q-2.5 1.6-.5 5t5.5 5q3.7 1.6 4.5-1.7l-3-1.6-1.3 1.3q-2.5-1.1-3.7-3.7l1.2-1.4-1.3-2.9Z" />
                </Svg>
            ) : <IconMessage size={size} color={color} />}
        </View>
    );
}
