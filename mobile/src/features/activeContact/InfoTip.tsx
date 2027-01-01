import { useRef, useState, type ReactNode } from "react";
import { Pressable, View, type StyleProp, type ViewStyle } from "react-native";
import { useI18n } from "../../i18n";
import { IconInfo } from "../../icons";
import {
    controlBackground,
    radii,
    sizes,
    spacing,
    usePlane,
    useTheme,
} from "../../theme";
import { AppText } from "../../ui";
import { focusModality, focusRing, useFocusRing } from "../../ui/focus";

export type ActiveContactInfoKey =
    | "target"
    | "phone"
    | "line"
    | "destination"
    | "assistant";

type InfoCopy = {
    readonly ariaKey: string;
    readonly textKeys: readonly string[];
};

const INFO_COPY: Record<ActiveContactInfoKey, InfoCopy> = {
    target: {
        ariaKey: "activeContact.infoTarget.aria",
        textKeys: ["activeContact.infoTarget"],
    },
    phone: {
        ariaKey: "activeContact.infoPhone.aria",
        textKeys: ["activeContact.infoPhone"],
    },
    line: {
        ariaKey: "activeContact.infoLine.aria",
        textKeys: ["activeContact.infoLine"],
    },
    destination: {
        ariaKey: "activeContact.infoDestination.aria",
        textKeys: ["activeContact.infoDestination", "activeContact.infoDestinationShared"],
    },
    assistant: {
        ariaKey: "activeContact.infoAssistant.aria",
        textKeys: ["activeContact.infoAssistant"],
    },
};

type InfoTriggerProps = {
    infoKey: ActiveContactInfoKey;
    open: boolean;
    onToggle: (focusTrigger: () => void) => void;
};

function InfoTrigger({ infoKey, open, onToggle }: InfoTriggerProps) {
    const { translate: t } = useI18n();
    const { tokens, mode } = useTheme();
    const plane = usePlane();
    const { keyboardFocused, focusHandlers } = useFocusRing();
    const [hovered, setHovered] = useState(false);
    const triggerRef = useRef<unknown>(null);
    const focusTrigger = () => {
        const node = triggerRef.current as { focus?: () => void } | null;
        node?.focus?.();
    };
    return (
        <Pressable
            ref={triggerRef as never}
            testID={`active-contact-info-${infoKey}`}
            role="button"
            accessibilityLabel={t(INFO_COPY[infoKey].ariaKey)}
            accessibilityState={{ expanded: open }}
            aria-expanded={open}
            onPress={() => onToggle(focusTrigger)}
            onPressIn={focusHandlers.onPointerDown}
            onFocus={() => {
                focusHandlers.onFocus();
                if (!open && focusModality() === "keyboard") onToggle(focusTrigger);
            }}
            onBlur={() => {
                focusHandlers.onBlur();
                setHovered(false);
            }}
            onHoverIn={() => setHovered(true)}
            onHoverOut={() => setHovered(false)}
            style={[
                {
                    width: sizes.minTapTarget,
                    height: sizes.minTapTarget,
                    minWidth: sizes.minTapTarget,
                    minHeight: sizes.minTapTarget,
                    alignItems: "center",
                    justifyContent: "center",
                    borderRadius: radii.item,
                    backgroundColor:
                        open || hovered
                            ? controlBackground(plane, mode, "active")
                            : "transparent",
                },
                focusRing(keyboardFocused, tokens),
            ]}
        >
            <IconInfo
                size={18}
                color={open || hovered ? tokens.pophAccentInk : tokens.popTextMuted}
            />
        </Pressable>
    );
}

function InfoPopover({ infoKey }: { infoKey: ActiveContactInfoKey }) {
    const { translate: t } = useI18n();
    const { tokens } = useTheme();
    const copy = INFO_COPY[infoKey];
    return (
        <View
            testID={`active-contact-info-popover-${infoKey}`}
            role="tooltip"
            style={{
                position: "absolute",
                top: sizes.minTapTarget,
                left: 0,
                right: 0,
                zIndex: 40,
                elevation: 12,
                borderRadius: radii.button,
                padding: spacing.lg,
                gap: spacing.sm,
                backgroundColor: tokens.popSurfaceHover,
                shadowOpacity: 0.2,
                shadowRadius: 12,
                shadowOffset: { width: 0, height: 4 },
            }}
        >
            {copy.textKeys.map((key) => (
                <AppText
                    key={key}
                    variant="bodySm"
                    tone="secondary"
                    style={{ lineHeight: 17 }}
                >
                    {t(key)}
                </AppText>
            ))}
        </View>
    );
}

export function InfoOverlay({ onPress }: { onPress: () => void }) {
    return (
        <Pressable
            testID="active-contact-info-overlay"
            accessible={false}
            importantForAccessibility="no"
            aria-hidden
            onPress={onPress}
            style={{
                position: "absolute",
                top: 0,
                right: 0,
                bottom: 0,
                left: 0,
                zIndex: 20,
            }}
        />
    );
}

export type FieldGroupProps = {
    label: string;
    infoKey: ActiveContactInfoKey;
    testID?: string;
    openInfo: ActiveContactInfoKey | null;
    onToggleInfo: (key: ActiveContactInfoKey, focusTrigger: () => void) => void;
    children?: ReactNode;
    style?: StyleProp<ViewStyle>;
};

export function FieldGroup({
    label,
    infoKey,
    testID,
    openInfo,
    onToggleInfo,
    children,
    style,
}: FieldGroupProps) {
    const { tokens, fontFamilies } = useTheme();
    const open = openInfo === infoKey;
    return (
        <View
            testID={testID}
            style={[{ gap: spacing.sm, position: "relative" }, open ? { zIndex: 30 } : null, style]}
        >
            <View
                style={{
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.xs,
                    minHeight: sizes.minTapTarget,
                }}
            >
                <AppText
                    variant="bodySm"
                    style={{ color: tokens.popTextSecondary, fontFamily: fontFamilies.sansSemibold }}
                >
                    {label}
                </AppText>
                <InfoTrigger
                    infoKey={infoKey}
                    open={open}
                    onToggle={(focusTrigger) => onToggleInfo(infoKey, focusTrigger)}
                />
            </View>
            {open ? <InfoPopover infoKey={infoKey} /> : null}
            {children === undefined ? null : (
                <View style={{ gap: spacing.sm }}>{children}</View>
            )}
        </View>
    );
}
