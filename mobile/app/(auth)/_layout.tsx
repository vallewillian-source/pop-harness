import { Stack } from "expo-router";
import { useTheme } from "../../src/theme";

export default function AuthLayoutRoute() {
    const { tokens } = useTheme();
    return (
        <Stack
            screenOptions={{
                headerShown: false,
                contentStyle: { backgroundColor: tokens.popBg },
            }}
        />
    );
}
