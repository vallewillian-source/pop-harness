import { Stack } from "expo-router";
import { StatusBar } from "expo-status-bar";
import { initPlatform } from "../src/core/init";
import { UiConfigProvider } from "../src/core/uiConfig";
import { I18nProvider } from "../src/i18n";
import { RouteGuard, SessionProvider } from "../src/session";
import { ThemeProvider } from "../src/theme";

initPlatform();

export default function RootLayout() {
    return (
        <ThemeProvider>
            <I18nProvider>
                <UiConfigProvider>
                    <SessionProvider>
                        <RouteGuard>
                            <Stack screenOptions={{ headerShown: false }} />
                        </RouteGuard>
                        <StatusBar style="light" />
                    </SessionProvider>
                </UiConfigProvider>
            </I18nProvider>
        </ThemeProvider>
    );
}
