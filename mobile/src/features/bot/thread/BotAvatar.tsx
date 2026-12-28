import { View } from "react-native";
import { useI18n } from "../../../i18n";
import { MascotIcon } from "../../../icons";

export type BotAvatarProps = {
    size?: number;
    testID?: string;
};

export function BotAvatar({ size = 32, testID = "bot-avatar" }: BotAvatarProps) {
    const { translate } = useI18n();
    return (
        <View
            testID={testID}
            accessible
            accessibilityRole="image"
            accessibilityLabel={translate("assistant.headerTitle")}
            style={{ width: size, height: size }}
        >
            <MascotIcon size={size} testID={`${testID}-image`} />
        </View>
    );
}
