import { Image, View } from "react-native";
import { useI18n } from "../../../i18n";
import { IconBot } from "../../../icons";
import { radii, useTheme } from "../../../theme";

function resolveAssetUri(value: unknown): string {
    if (typeof value === "string") return value;
    if (value !== null && typeof value === "object" && "uri" in value) {
        const uri = (value as { uri?: unknown }).uri;
        return typeof uri === "string" ? uri : "";
    }
    if (typeof value === "number") {
        const resolver = (Image as unknown as {
            resolveAssetSource?: (id: number) => { uri?: string } | null;
        }).resolveAssetSource;
        return resolver?.(value)?.uri ?? "";
    }
    return "";
}

const avatarAsset: unknown = require("../../../../assets/popbot-avatar.png");
const avatarUri = resolveAssetUri(avatarAsset);

export type BotAvatarProps = {
    size?: number;
    testID?: string;
};

export function BotAvatar({ size = 32, testID = "bot-avatar" }: BotAvatarProps) {
    const { translate } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            testID={testID}
            accessible
            accessibilityRole="image"
            accessibilityLabel={translate("assistant.headerTitle")}
            style={{
                width: size,
                height: size,
                borderRadius: radii.avatar,
                overflow: "hidden",
                alignItems: "center",
                justifyContent: "center",
                backgroundColor: tokens.popSurfaceRaised,
                borderWidth: 1,
                borderColor: tokens.popLine,
            }}
        >
            {avatarUri === "" ? (
                <IconBot size={Math.round(size * 0.6)} color={tokens.popTextSecondary} />
            ) : (
                <Image
                    testID={`${testID}-image`}
                    source={{ uri: avatarUri }}
                    resizeMode="cover"
                    style={{ width: size, height: size }}
                />
            )}
        </View>
    );
}
