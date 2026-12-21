import { Stack } from "expo-router";
import { StatusBar } from "expo-status-bar";
import { initPlatform } from "../src/core/init";
import { UiConfigProvider } from "../src/core/uiConfig";

initPlatform();

export default function RootLayout() {
    return (
        <UiConfigProvider>
            <Stack screenOptions={{ headerShown: false }} />
            <StatusBar style="light" />
        </UiConfigProvider>
    );
}
