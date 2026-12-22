import { useContext, type ReactNode } from "react";
import {
    Image,
    KeyboardAvoidingView,
    Pressable,
    ScrollView,
    View,
} from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { useUiConfig } from "../../core/uiConfig";
import { useI18n, type Locale } from "../../i18n";
import { IconCheck } from "../../icons";
import { radii, sizes, spacing, useTheme } from "../../theme";
import { AppText, Surface } from "../../ui";

const LOCALE_ORDER: Locale[] = ["pt-BR", "en-US"];
const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };

function localeShort(locale: Locale): string {
    return locale === "pt-BR" ? "PT" : "EN";
}

function localeLabel(locale: Locale): string {
    return locale === "pt-BR" ? "common.languagePortuguese" : "common.languageEnglish";
}

function BrandLogo() {
    const config = useUiConfig();
    if (config.logo_url !== "") {
        return (
            <Image
                testID="auth-logo"
                source={{ uri: config.logo_url }}
                accessibilityLabel={config.product_name}
                resizeMode="contain"
                style={{ height: 28, width: 160 }}
            />
        );
    }
    return (
        <AppText
            testID="auth-logo"
            variant="titleMd"
            tone="primary"
            numberOfLines={1}
            style={{ flexShrink: 1 }}
        >
            {config.product_name}
        </AppText>
    );
}

function AuthPreferences() {
    const { translate, locale, setLocale } = useI18n();
    const { tokens } = useTheme();
    return (
        <View
            testID="auth-preferences"
            accessibilityLabel={translate("login.preferencesLabel")}
            style={{ flexDirection: "row", alignItems: "center", gap: spacing.xs }}
        >
            {LOCALE_ORDER.map((item) => {
                const active = locale === item;
                const short = localeShort(item);
                const label = `${short} — ${translate(localeLabel(item))}`;
                return (
                    <Pressable
                        key={item}
                        testID={`auth-locale-${item}`}
                        accessibilityRole="button"
                        accessibilityLabel={label}
                        accessibilityState={{ selected: active }}
                        onPress={() => setLocale(item)}
                        style={{
                            minHeight: sizes.minTapTarget,
                            minWidth: sizes.minTapTarget,
                            alignItems: "center",
                            justifyContent: "center",
                            paddingHorizontal: spacing.md,
                            borderRadius: radii.chip,
                            borderWidth: 1,
                            borderColor: active ? tokens.pophAccentInk : tokens.popLine,
                            backgroundColor: active ? tokens.popAccentSoft : "transparent",
                        }}
                    >
                        <AppText
                            variant="labelMd"
                            style={{ color: active ? tokens.pophAccentInk : tokens.popTextMuted }}
                        >
                            {short}
                        </AppText>
                    </Pressable>
                );
            })}
        </View>
    );
}

function AuthLegal() {
    const { translate } = useI18n();
    const { spacing: gap } = useTheme();
    return (
        <View
            testID="auth-legal"
            style={{ alignItems: "center", gap: gap.xs, marginTop: "auto", paddingTop: gap.xl }}
        >
            <AppText variant="bodySm" tone="muted" align="center">
                {translate("login.legalCompany")}
            </AppText>
            <AppText variant="bodySm" tone="muted" align="center">
                {`${translate("login.legalTerms")} · ${translate("login.legalPrivacy")}`}
            </AppText>
        </View>
    );
}

export function AuthLayout({ children }: { children: ReactNode }) {
    const { tokens } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    return (
        <View testID="auth-layout" style={{ flex: 1, backgroundColor: tokens.popBg }}>
            <KeyboardAvoidingView testID="auth-kav" style={{ flex: 1 }} behavior="padding">
                <ScrollView
                    testID="auth-scroll"
                    style={{ flex: 1 }}
                    contentContainerStyle={{
                        flexGrow: 1,
                        paddingLeft: spacing.xl + insets.left,
                        paddingRight: spacing.xl + insets.right,
                        paddingTop: spacing.xl + insets.top,
                        paddingBottom: spacing.xxl + insets.bottom,
                        gap: spacing.xl,
                    }}
                    keyboardShouldPersistTaps="handled"
                    showsVerticalScrollIndicator={false}
                >
                    <View
                        style={{
                            flexDirection: "row",
                            alignItems: "center",
                            justifyContent: "space-between",
                            gap: spacing.md,
                        }}
                    >
                        <BrandLogo />
                        <AuthPreferences />
                    </View>
                    <View
                        style={{
                            width: "100%",
                            maxWidth: 440,
                            alignSelf: "center",
                            gap: spacing.xl,
                        }}
                    >
                        {children}
                    </View>
                    <AuthLegal />
                </ScrollView>
            </KeyboardAvoidingView>
        </View>
    );
}

export function AuthHead({
    eyebrow,
    title,
    subtitle,
    testID = "auth-head",
}: {
    eyebrow: string;
    title: string;
    subtitle?: string;
    testID?: string;
}) {
    return (
        <View testID={testID} style={{ gap: spacing.xs }}>
            <AppText testID={`${testID}-eyebrow`} variant="eyebrow" tone="muted">
                {eyebrow}
            </AppText>
            <AppText
                testID={`${testID}-title`}
                variant="displaySm"
                tone="primary"
                accessibilityRole="header"
            >
                {title}
            </AppText>
            {subtitle === undefined ? null : (
                <AppText testID={`${testID}-subtitle`} variant="bodyMd" tone="muted">
                    {subtitle}
                </AppText>
            )}
        </View>
    );
}

export function FormAlert({
    message,
    tone = "danger",
    testID = "auth-alert",
}: {
    message: string | null;
    tone?: "danger" | "warn" | "info";
    testID?: string;
}) {
    if (message === null || message === "") return null;
    const surfaceTone = tone === "danger" ? "danger" : tone === "warn" ? "warn" : "info";
    const textTone = tone === "danger" ? "danger" : tone === "warn" ? "warning" : "info";
    return (
        <View testID={testID} role="alert" accessibilityLiveRegion="polite">
            <Surface tone={surfaceTone} rounded="control" padding="lg" bordered>
                <AppText testID={`${testID}-text`} variant="bodySm" tone={textTone}>
                    {message}
                </AppText>
            </Surface>
        </View>
    );
}

export function Checkbox({
    checked,
    onChange,
    label,
    error = false,
    children,
    testID,
}: {
    checked: boolean;
    onChange: (value: boolean) => void;
    label: string;
    error?: boolean;
    children?: ReactNode;
    testID?: string;
}) {
    const { tokens } = useTheme();
    const borderColor = error ? tokens.popDanger : checked ? tokens.pophAccentInk : tokens.popLineStrong;
    return (
        <Pressable
            testID={testID}
            accessibilityRole="checkbox"
            accessibilityLabel={label}
            accessibilityState={{ checked }}
            onPress={() => onChange(!checked)}
            style={{
                minHeight: sizes.minTapTarget,
                flexDirection: "row",
                alignItems: "flex-start",
                gap: spacing.md,
                paddingVertical: spacing.xs,
            }}
        >
            <View
                testID={testID === undefined ? undefined : `${testID}-box`}
                style={{
                    width: 22,
                    height: 22,
                    marginTop: 1,
                    borderRadius: radii.chip,
                    borderWidth: 2,
                    borderColor,
                    backgroundColor: checked ? tokens.popAccent : "transparent",
                    alignItems: "center",
                    justifyContent: "center",
                }}
            >
                {checked ? <IconCheck size={14} color={tokens.popAccentText} /> : null}
            </View>
            <View style={{ flex: 1, minWidth: 0 }}>{children}</View>
        </Pressable>
    );
}

export function LinkButton({
    label,
    onPress,
    testID,
    align = "left",
}: {
    label: string;
    onPress: () => void;
    testID?: string;
    align?: "left" | "center" | "right";
}) {
    const { tokens } = useTheme();
    const alignSelf = align === "center" ? "center" : align === "right" ? "flex-end" : "flex-start";
    return (
        <Pressable
            testID={testID}
            accessibilityRole="link"
            accessibilityLabel={label}
            onPress={onPress}
            style={({ pressed }) => ({
                minHeight: sizes.minTapTarget,
                minWidth: sizes.minTapTarget,
                alignSelf,
                justifyContent: "center",
                paddingHorizontal: spacing.xs,
                opacity: pressed ? 0.7 : 1,
            })}
        >
            <AppText variant="labelMd" style={{ color: tokens.pophAccentInk }}>
                {label}
            </AppText>
        </Pressable>
    );
}
