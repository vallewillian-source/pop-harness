import { Platform } from "react-native";
import * as Haptics from "expo-haptics";

export function hapticsEnabled(platform: string): boolean {
    return platform !== "web";
}

export async function replyHaptic(platform: string = Platform.OS): Promise<void> {
    if (!hapticsEnabled(platform)) return;
    try {
        await Haptics.impactAsync(Haptics.ImpactFeedbackStyle.Light);
    } catch {
        return;
    }
}
