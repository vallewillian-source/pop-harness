import { useContext, type ReactNode } from "react";
import {
    Image,
    KeyboardAvoidingView,
    Pressable,
    ScrollView,
    useWindowDimensions,
    View,
    type StyleProp,
    type ViewStyle,
} from "react-native";
import { SafeAreaInsetsContext, type EdgeInsets } from "react-native-safe-area-context";
import { BrandLockup } from "../../brand/BrandMark";
import { useUiConfig } from "../../core/uiConfig";
import { useI18n, type Locale } from "../../i18n";
import { embeddedBrand } from "../../platform/brand";
import { controlBackground, radii, sizes, spacing, usePlane, useTheme } from "../../theme";
import { useKeyboardHeight } from "../../ui/useKeyboardOpen";
import { AppText, SelectionMark, Surface } from "../../ui";

const LOCALE_ORDER: Locale[] = ["pt-BR", "en-US"];
const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };
const CENTERED_MIN_HEIGHT = 720;
const CARD_MAX_WIDTH = 440;
const NARROW_WIDTH = 360;
const CARD_PADDING = 20;
const CARD_PADDING_NARROW = 16;
const BRAND_LOCKUP_HEIGHT = 28;

function localeShort(locale: Locale): string {
    return locale === "pt-BR" ? "PT" : "EN";
}

function localeLabel(locale: Locale): string {
    return locale === "pt-BR" ? "common.languagePortuguese" : "common.languageEnglish";
}

function BrandLogo() {
    const config = useUiConfig();
    const brand = embeddedBrand();
    if (brand?.lockupDark !== undefined || brand?.lockupLight !== undefined) {
        return (
            <BrandLockup
                testID="auth-logo"
                height={BRAND_LOCKUP_HEIGHT}
                brand={brand}
            />
        );
    }
    if (config.logo_url !== "") {
        return (
            <Image
                testID="auth-logo"
                source={{ uri: config.logo_url }}
                accessibilityLabel={config.product_name}
                resizeMode="contain"
                style={{ height: BRAND_LOCKUP_HEIGHT, width: 160 }}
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
    const { tokens, mode, fontFamilies } = useTheme();
    const plane = usePlane();
    const capsule = controlBackground(plane, mode, "rest");
    const active = controlBackground(plane, mode, "active");
    return (
        <View
            testID="auth-preferences"
            accessibilityLabel={translate("login.preferencesLabel")}
            style={{
                flexDirection: "row",
                alignItems: "center",
                backgroundColor: capsule,
                borderRadius: radii.button,
                overflow: "hidden",
            }}
        >
            {LOCALE_ORDER.map((item) => {
                const selected = locale === item;
                const short = localeShort(item);
                const label = `${short} — ${translate(localeLabel(item))}`;
                return (
                    <Pressable
                        key={item}
                        testID={`auth-locale-${item}`}
                        accessibilityRole="button"
                        accessibilityLabel={label}
                        accessibilityState={{ selected }}
                        onPress={() => setLocale(item)}
                        style={{
                            minHeight: sizes.minTapTarget,
                            minWidth: sizes.minTapTarget,
                            alignItems: "center",
                            justifyContent: "center",
                            paddingHorizontal: spacing.lg,
                            backgroundColor: selected ? active : "transparent",
                        }}
                    >
                        <AppText
                            variant="labelMd"
                            style={{
                                fontFamily: selected
                                    ? fontFamilies.sansSemibold
                                    : fontFamilies.sansRegular,
                                fontWeight: selected ? "600" : "400",
                                color: selected ? tokens.pophAccentInk : tokens.popTextMuted,
                            }}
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
    const { width, height } = useWindowDimensions();
    const keyboardHeight = useKeyboardHeight();
    const centered = keyboardHeight === 0 && height >= CENTERED_MIN_HEIGHT;
    const cardPadding = width < NARROW_WIDTH ? CARD_PADDING_NARROW : CARD_PADDING;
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
                            minHeight: sizes.minTapTarget,
                        }}
                    >
                        <BrandLogo />
                        <AuthPreferences />
                    </View>
                    <View
                        testID="auth-center"
                        style={{
                            flexGrow: 1,
                            width: "100%",
                            alignItems: "center",
                            justifyContent: centered ? "center" : "flex-start",
                        }}
                    >
                        <View style={{ width: "100%", maxWidth: CARD_MAX_WIDTH }}>
                            <Surface
                                testID="auth-card"
                                tone="card"
                                rounded="card"
                                padding={cardPadding}
                            >
                                <View style={{ gap: spacing.xl }}>{children}</View>
                            </Surface>
                        </View>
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
    const { fontFamilies } = useTheme();
    return (
        <View testID={testID} style={{ gap: spacing.md }}>
            <AppText
                testID={`${testID}-eyebrow`}
                variant="eyebrow"
                tone="mutedCard"
                style={{
                    fontFamily: fontFamilies.monoRegular,
                    fontSize: 11,
                    lineHeight: 13,
                    letterSpacing: 0.66,
                    fontWeight: "400",
                }}
            >
                {eyebrow}
            </AppText>
            <AppText
                testID={`${testID}-title`}
                variant="displaySm"
                tone="primary"
                accessibilityRole="header"
                style={{
                    fontFamily: fontFamilies.sansBold,
                    fontSize: 28,
                    lineHeight: 34,
                    letterSpacing: -0.56,
                    fontWeight: "700",
                    flexShrink: 1,
                }}
            >
                {title}
            </AppText>
            {subtitle === undefined ? null : (
                <AppText
                    testID={`${testID}-subtitle`}
                    variant="bodyMd"
                    tone="mutedCard"
                    style={{ fontSize: 14, lineHeight: 21 }}
                >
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
            <Surface tone={surfaceTone} rounded="control" padding="lg">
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
    children,
    testID,
}: {
    checked: boolean;
    onChange: (value: boolean) => void;
    label: string;
    children?: ReactNode;
    testID?: string;
}) {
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
            <SelectionMark
                testID={testID === undefined ? undefined : `${testID}-box`}
                checked={checked}
                size={22}
                style={{ marginTop: 1 }}
            />
            <View style={{ flex: 1, minWidth: 0 }}>{children}</View>
        </Pressable>
    );
}

export function LinkButton({
    label,
    onPress,
    testID,
    align = "left",
    style,
}: {
    label: string;
    onPress: () => void;
    testID?: string;
    align?: "left" | "center" | "right";
    style?: StyleProp<ViewStyle>;
}) {
    const { tokens } = useTheme();
    const alignSelf = align === "center" ? "center" : align === "right" ? "flex-end" : "flex-start";
    return (
        <Pressable
            testID={testID}
            accessibilityRole="link"
            accessibilityLabel={label}
            onPress={onPress}
            style={({ pressed }) => [
                {
                    minHeight: sizes.minTapTarget,
                    minWidth: sizes.minTapTarget,
                    alignSelf,
                    justifyContent: "center",
                    paddingHorizontal: spacing.xs,
                    opacity: pressed ? 0.7 : 1,
                },
                style,
            ]}
        >
            <AppText variant="labelMd" style={{ color: tokens.pophAccentInk }}>
                {label}
            </AppText>
        </Pressable>
    );
}
