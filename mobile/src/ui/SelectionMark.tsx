import { View, type StyleProp, type ViewStyle } from "react-native";
import { radii, useTheme } from "../theme";
import { IconCheck } from "../icons";

export type SelectionMarkProps = {
    checked: boolean;
    shape?: "square" | "round";
    size?: number;
    disabled?: boolean;
    testID?: string;
    style?: StyleProp<ViewStyle>;
};

export function SelectionMark({
    checked,
    shape = "square",
    size = 22,
    disabled = false,
    testID,
    style,
}: SelectionMarkProps) {
    const { tokens } = useTheme();
    return (
        <View
            testID={testID}
            pointerEvents="none"
            style={[
                {
                    width: size,
                    height: size,
                    borderRadius: shape === "round" ? radii.full : radii.chip,
                    alignItems: "center",
                    justifyContent: "center",
                    backgroundColor: checked ? tokens.popAccent : tokens.pophLineReader,
                    opacity: disabled ? 0.4 : 1,
                },
                style,
            ]}
        >
            {checked ? (
                <IconCheck size={Math.round(size * 0.64)} color={tokens.popAccentText} />
            ) : null}
        </View>
    );
}
