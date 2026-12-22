import {
    useContext,
    useEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
    type RefObject,
} from "react";
import {
    KeyboardAvoidingView,
    Modal,
    Platform,
    Pressable,
    ScrollView,
    Text,
    TextInput,
    View,
    useWindowDimensions,
    type TextInputInstance,
    type TextStyle,
} from "react-native";
import {
    SafeAreaInsetsContext,
    SafeAreaProvider,
    type EdgeInsets,
} from "react-native-safe-area-context";
import Svg, { Path } from "react-native-svg";
import {
    emojiLabel,
    loadEmojiData,
    searchEmojis,
    skinLabel,
    type Emoji,
    type EmojiDataset,
} from "@console/components/emoji/emojiData";
import { useI18n } from "../../../i18n";
import {
    GLYPH_STROKE_WIDTH,
    GLYPH_VIEWBOX,
    IconClose,
    IconSearch,
} from "../../../icons";
import { controlBackground, radii, spacing, useTheme } from "../../../theme";
import { AppText, Button, IconButton } from "../../../ui";
import { focusRing, useFocusRing } from "../../../ui/focus";
import { useKeyboardHeight } from "../../../ui/useKeyboardOpen";
import { EmojiGrid, gridCellSize, gridColumnsForWidth, type EmojiGridItem } from "./EmojiGrid";
import { deviceAndroidApiLevel, filterEmojisForDevice } from "./emojiAvailability";
import { useMobileRecentEmojis } from "./useMobileRecentEmojis";

const ZERO_INSETS: EdgeInsets = { top: 0, right: 0, bottom: 0, left: 0 };
const SHEET_HEIGHT_RATIO = 0.55;

const CATEGORY_GLYPHS: Record<string, string> = {
    recents: "🕘",
    "0": "😀",
    "1": "👋",
    "3": "🐶",
    "4": "🍎",
    "5": "🚗",
    "6": "⚽",
    "7": "💡",
    "8": "❤️",
    "9": "🚩",
};

type EmojiCategory = "recents" | number;

type CategoryTab = {
    id: EmojiCategory;
    label: string;
    glyph: string;
};

export type EmojiSheetProps = {
    visible: boolean;
    onClose: () => void;
    onClosed?: () => void;
    onSelect: (emoji: string) => void;
    onDelete: () => void;
    testID?: string;
    loadDataset?: () => Promise<EmojiDataset>;
};

type EmojiSheetState = {
    translate: (key: string, params?: Record<string, string | number>) => string;
    locale: string;
    query: string;
    setQuery: (value: string) => void;
    activeCategory: EmojiCategory;
    selectCategory: (category: EmojiCategory) => void;
    searchRef: RefObject<TextInputInstance | null>;
    autoFocusSearch: boolean;
    failed: boolean;
    loading: boolean;
    retry: () => void;
    clearSearch: () => void;
    categories: CategoryTab[];
    sectionLabel: string;
    items: EmojiGridItem[];
    recentsLoading: boolean;
    handleSelect: (item: EmojiGridItem) => void;
};

function BackspaceGlyph({ size = 16, color }: { size?: number; color?: string }) {
    return (
        <Svg
            width={size}
            height={size}
            viewBox={GLYPH_VIEWBOX}
            fill="none"
            stroke={color ?? "currentColor"}
            strokeWidth={GLYPH_STROKE_WIDTH}
            strokeLinecap="round"
            strokeLinejoin="round"
        >
            <Path d="M9 6h10a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H9l-5-6Z" />
            <Path d="m12 10 4 4m0-4-4 4" />
        </Svg>
    );
}

function useEmojiSheetState(
    props: EmojiSheetProps,
    translate: (key: string, params?: Record<string, string | number>) => string,
    locale: string,
): EmojiSheetState {
    const loadRef = useRef(props.loadDataset ?? loadEmojiData);
    loadRef.current = props.loadDataset ?? loadEmojiData;
    const [dataset, setDataset] = useState<EmojiDataset | null>(null);
    const [loading, setLoading] = useState(false);
    const [failed, setFailed] = useState(false);
    const [retryToken, setRetryToken] = useState(0);
    const [query, setQuery] = useState("");
    const [activeCategory, setActiveCategory] = useState<EmojiCategory>("recents");
    const [searchFocusUsed, setSearchFocusUsed] = useState(false);
    const openedRef = useRef(false);
    const searchRef = useRef<TextInputInstance | null>(null);
    const { recents, ready: recentsReady, pushRecent } = useMobileRecentEmojis();
    const visible = props.visible;
    const autoFocusSearch = visible && !searchFocusUsed;

    useEffect(() => {
        if (visible) {
            openedRef.current = true;
            return;
        }
        if (openedRef.current) {
            setSearchFocusUsed(true);
            setQuery("");
            setActiveCategory("recents");
        }
    }, [visible]);

    useEffect(() => {
        if (!visible || !autoFocusSearch) return;
        const timer = setTimeout(() => {
            searchRef.current?.focus();
        }, 0);
        return () => {
            clearTimeout(timer);
        };
    }, [autoFocusSearch, visible]);

    useEffect(() => {
        if (!visible) return;
        if (dataset !== null) return;
        let active = true;
        setLoading(true);
        setFailed(false);
        loadRef
            .current()
            .then((loaded) => {
                if (!active) return;
                setDataset(loaded);
                setLoading(false);
            })
            .catch(() => {
                if (!active) return;
                setLoading(false);
                setFailed(true);
            });
        return () => {
            active = false;
        };
    }, [dataset, retryToken, visible]);

    const apiLevel = deviceAndroidApiLevel();
    const supportedEmojis = useMemo(
        () => (dataset === null ? [] : filterEmojisForDevice(dataset.emojis, apiLevel)),
        [apiLevel, dataset],
    );
    const supportedHexcodes = useMemo(
        () => new Set(supportedEmojis.map((emoji) => emoji.hexcode)),
        [supportedEmojis],
    );
    const emojiByUnicode = useMemo(() => {
        const map = new Map<string, Emoji>();
        if (dataset === null) return map;
        for (const emoji of dataset.emojis) {
            map.set(emoji.unicode, emoji);
            for (const skin of emoji.skins) map.set(skin.unicode, emoji);
        }
        return map;
    }, [dataset]);
    const labelByUnicode = useMemo(() => {
        const map = new Map<string, string>();
        if (dataset === null) return map;
        for (const emoji of dataset.emojis) {
            map.set(emoji.unicode, emojiLabel(emoji, locale));
            for (const skin of emoji.skins) map.set(skin.unicode, skinLabel(skin, locale));
        }
        return map;
    }, [dataset, locale]);

    const searching = query.trim() !== "";
    const categories = useMemo<CategoryTab[]>(() => {
        if (dataset === null) return [];
        const tabs: CategoryTab[] = [
            {
                id: "recents",
                label: translate("conversation.emojiRecents"),
                glyph: CATEGORY_GLYPHS.recents ?? "🕘",
            },
        ];
        for (const group of dataset.groups) {
            const glyph =
                CATEGORY_GLYPHS[String(group.order)] ??
                supportedEmojis.find((emoji) => emoji.group === group.order)?.unicode ??
                "";
            tabs.push({
                id: group.order,
                label: locale === "pt-BR" ? group.labelPt : group.label,
                glyph,
            });
        }
        return tabs;
    }, [dataset, locale, supportedEmojis, translate]);

    const section = useMemo<{ label: string; items: EmojiGridItem[] }>(() => {
        if (searching) {
            if (dataset === null) {
                return { label: translate("conversation.emojiSearchResults"), items: [] };
            }
            const results = searchEmojis(dataset, query)
                .filter((emoji) => supportedHexcodes.has(emoji.hexcode))
                .map((emoji) => ({
                    key: emoji.hexcode,
                    unicode: emoji.unicode,
                    label: emojiLabel(emoji, locale),
                }));
            return { label: translate("conversation.emojiSearchResults"), items: results };
        }
        if (activeCategory === "recents") {
            const items = recents
                .map((unicode, index) => {
                    const emoji = emojiByUnicode.get(unicode) ?? null;
                    if (emoji !== null && !supportedHexcodes.has(emoji.hexcode)) return null;
                    return {
                        key: `recent-${String(index)}-${unicode}`,
                        unicode,
                        label: labelByUnicode.get(unicode) ?? unicode,
                    };
                })
                .filter((entry): entry is EmojiGridItem => entry !== null);
            return { label: translate("conversation.emojiRecents"), items };
        }
        if (dataset === null) return { label: "", items: [] };
        const group = dataset.groups.find((candidate) => candidate.order === activeCategory);
        const items = supportedEmojis
            .filter((emoji) => emoji.group === activeCategory)
            .map((emoji) => ({
                key: emoji.hexcode,
                unicode: emoji.unicode,
                label: emojiLabel(emoji, locale),
            }));
        const label =
            group === undefined
                ? translate("conversation.emojiRecents")
                : locale === "pt-BR"
                  ? group.labelPt
                  : group.label;
        return { label, items };
    }, [
        activeCategory,
        dataset,
        emojiByUnicode,
        labelByUnicode,
        locale,
        query,
        recents,
        searching,
        supportedEmojis,
        supportedHexcodes,
        translate,
    ]);

    const selectCategory = (category: EmojiCategory) => {
        setQuery("");
        setActiveCategory(category);
    };

    const clearSearch = () => {
        setQuery("");
        searchRef.current?.focus();
    };

    const retry = () => {
        setFailed(false);
        setLoading(true);
        setRetryToken((value) => value + 1);
    };

    const handleSelect = (item: EmojiGridItem) => {
        pushRecent(item.unicode);
        props.onSelect(item.unicode);
    };

    return {
        translate,
        locale,
        query,
        setQuery,
        activeCategory,
        selectCategory,
        searchRef,
        autoFocusSearch,
        failed,
        loading,
        retry,
        clearSearch,
        categories,
        sectionLabel: section.label,
        items: section.items,
        recentsLoading: !searching && activeCategory === "recents" && !recentsReady,
        handleSelect,
    };
}

function NativeSheetInsets({ children }: { children: ReactNode }) {
    const parent = useContext(SafeAreaInsetsContext);
    if (parent === null) {
        return (
            <SafeAreaInsetsContext.Provider value={ZERO_INSETS}>
                <SafeAreaProvider>{children}</SafeAreaProvider>
            </SafeAreaInsetsContext.Provider>
        );
    }
    return <SafeAreaProvider>{children}</SafeAreaProvider>;
}

type EmojiSheetWindowProps = EmojiSheetProps & {
    state: EmojiSheetState;
};

function EmojiSheetWindow({ onClose, onDelete, testID = "emoji-sheet", state }: EmojiSheetWindowProps) {
    const { tokens, mode, typography } = useTheme();
    const insets = useContext(SafeAreaInsetsContext) ?? ZERO_INSETS;
    const { width: windowWidth, height: windowHeight } = useWindowDimensions();
    const keyboardHeight = useKeyboardHeight();
    const keyboardOpen = keyboardHeight > 0;
    const web = Platform.OS === "web";
    const topInset = web ? 0 : insets.top;
    const leftInset = web ? 0 : insets.left;
    const rightInset = web ? 0 : insets.right;
    const bottomInset = web || keyboardOpen ? 0 : insets.bottom;
    const columns = gridColumnsForWidth(windowWidth);
    const cellSize = gridCellSize(windowWidth, columns);
    const availableHeight = Math.max(220, windowHeight - keyboardHeight - topInset);
    const sheetHeight = Math.max(
        240,
        Math.min(Math.round(windowHeight * SHEET_HEIGHT_RATIO), availableHeight),
    );
    const { keyboardFocused, focusHandlers } = useFocusRing();
    const showLoading =
        state.failed === false &&
        (state.loading || state.recentsLoading || state.categories.length === 0);
    const loadingLabel = state.translate("conversation.emojiLoading");

    let content: ReactNode;
    if (state.failed) {
        content = (
            <View
                testID={`${testID}-error`}
                role="alert"
                accessibilityLiveRegion="assertive"
                style={{
                    flex: 1,
                    alignItems: "center",
                    justifyContent: "center",
                    gap: spacing.lg,
                    paddingHorizontal: spacing.xl,
                }}
            >
                <AppText variant="bodyMd" tone="danger">
                    {state.translate("conversation.emojiLoadError")}
                </AppText>
                <Button
                    testID={`${testID}-retry`}
                    variant="secondary"
                    size="sm"
                    onPress={state.retry}
                    style={{ alignSelf: "center" }}
                >
                    {state.translate("conversation.emojiRetry")}
                </Button>
            </View>
        );
    } else if (showLoading) {
        content = (
            <View
                testID={`${testID}-loading`}
                role="status"
                accessibilityLiveRegion="polite"
                style={{
                    flex: 1,
                    alignItems: "center",
                    justifyContent: "center",
                    gap: spacing.lg,
                }}
            >
                <View
                    accessibilityElementsHidden
                    importantForAccessibility="no-hide-descendants"
                    aria-hidden
                    style={{ flexDirection: "row", flexWrap: "wrap", width: columns * cellSize }}
                >
                    {Array.from({ length: columns * 3 }, (_, index) => (
                        <View
                            key={index}
                            style={{
                                width: cellSize,
                                height: cellSize,
                                alignItems: "center",
                                justifyContent: "center",
                            }}
                        >
                            <View
                                style={{
                                    width: 28,
                                    height: 28,
                                    borderRadius: radii.full,
                                    backgroundColor: tokens.popSurfaceHover,
                                }}
                            />
                        </View>
                    ))}
                </View>
                <AppText variant="bodySm" tone="muted">
                    {loadingLabel}
                </AppText>
            </View>
        );
    } else if (state.query.trim() !== "" && state.items.length === 0) {
        content = (
            <View
                testID={`${testID}-no-results`}
                role="status"
                accessibilityLiveRegion="polite"
                style={{
                    flex: 1,
                    alignItems: "center",
                    justifyContent: "center",
                    gap: spacing.lg,
                    paddingHorizontal: spacing.xl,
                }}
            >
                <AppText variant="bodyMd" tone="secondary">
                    {state.translate("conversation.emojiNoResults")}
                </AppText>
                <Button
                    testID={`${testID}-clear-search`}
                    variant="subtle"
                    size="sm"
                    onPress={state.clearSearch}
                    style={{ alignSelf: "center" }}
                >
                    {state.translate("conversation.emojiClearSearch")}
                </Button>
            </View>
        );
    } else {
        content = (
            <EmojiGrid
                testID={`${testID}-grid`}
                items={state.items}
                columns={columns}
                cellSize={cellSize}
                onSelect={state.handleSelect}
            />
        );
    }

    const searchField = (
        <View
            style={[
                {
                    flex: 1,
                    minWidth: 0,
                    height: 44,
                    flexDirection: "row",
                    alignItems: "center",
                    gap: spacing.md,
                    paddingHorizontal: spacing.lg,
                    borderRadius: radii.button,
                    backgroundColor: controlBackground("card", mode, "rest"),
                },
                focusRing(keyboardFocused, tokens),
            ]}
        >
            <IconSearch size={16} color={tokens.pophTextMutedStrong} />
            <TextInput
                ref={state.searchRef}
                testID={`${testID}-search-input`}
                accessibilityLabel={state.translate("conversation.emojiSearchLabel")}
                value={state.query}
                onChangeText={state.setQuery}
                placeholder={state.translate("conversation.emojiSearchPlaceholder")}
                placeholderTextColor={tokens.pophTextMutedStrong}
                selectionColor={tokens.pophAccentInk}
                cursorColor={tokens.pophAccentInk}
                autoFocus={state.autoFocusSearch}
                autoCorrect={false}
                autoCapitalize="none"
                returnKeyType="search"
                onFocus={focusHandlers.onFocus}
                onBlur={focusHandlers.onBlur}
                onPressIn={focusHandlers.onPointerDown}
                style={[
                    typography.bodyMd,
                    {
                        flex: 1,
                        minWidth: 0,
                        height: 44,
                        paddingVertical: 0,
                        paddingHorizontal: 0,
                        color: tokens.popTextPrimary,
                        outlineWidth: 0,
                        outlineStyle: "solid",
                        outlineColor: "transparent",
                    },
                    web ? ({ caretColor: tokens.pophAccentInk } as TextStyle) : null,
                ]}
            />
            {state.query !== "" ? (
                <Pressable
                    testID={`${testID}-clear`}
                    accessibilityRole="button"
                    accessibilityLabel={state.translate("conversation.emojiClearSearch")}
                    onPress={state.clearSearch}
                    style={{
                        width: 44,
                        height: 44,
                        alignItems: "center",
                        justifyContent: "center",
                        borderRadius: radii.full,
                    }}
                >
                    <IconClose size={14} color={tokens.popTextSecondary} />
                </Pressable>
            ) : null}
        </View>
    );

    return (
        <KeyboardAvoidingView
            testID={`${testID}-kav`}
            behavior="padding"
            style={{ flex: 1 }}
        >
            <View style={{ flex: 1, justifyContent: "flex-end" }}>
                <Pressable
                    testID={`${testID}-backdrop`}
                    importantForAccessibility="no"
                    aria-hidden
                    onPress={onClose}
                    style={{
                        position: "absolute",
                        top: 0,
                        right: 0,
                        bottom: 0,
                        left: 0,
                        backgroundColor: tokens.popBg,
                        opacity: 0.55,
                    }}
                />
                <View
                    pointerEvents="box-none"
                    style={{
                        flex: 1,
                        justifyContent: "flex-end",
                        paddingTop: topInset,
                    }}
                >
                    <View
                        testID={testID}
                        role="dialog"
                        aria-modal
                        accessibilityViewIsModal
                        accessibilityLabel={state.translate("conversation.emojiPickerTitle")}
                        style={{
                            width: "100%",
                            height: sheetHeight,
                            maxHeight: "100%",
                            paddingLeft: leftInset,
                            paddingRight: rightInset,
                            paddingTop: spacing.md,
                            paddingBottom: spacing.xl + bottomInset,
                            borderTopLeftRadius: radii.card,
                            borderTopRightRadius: radii.card,
                            backgroundColor: tokens.popSurfaceRaised,
                            elevation: 12,
                            shadowOpacity: 0.2,
                            shadowRadius: 12,
                            shadowOffset: { width: 0, height: 4 },
                        }}
                    >
                        <View
                            accessibilityElementsHidden
                            importantForAccessibility="no-hide-descendants"
                            aria-hidden
                            style={{
                                width: 36,
                                height: 4,
                                alignSelf: "center",
                                marginBottom: spacing.lg,
                                borderRadius: radii.full,
                                backgroundColor: tokens.popLine,
                            }}
                        />
                        <View
                            style={{
                                flexDirection: "row",
                                alignItems: "center",
                                gap: spacing.xs,
                                paddingHorizontal: spacing.xl,
                            }}
                        >
                            {searchField}
                            <IconButton
                                testID={`${testID}-delete`}
                                label={state.translate("conversation.emojiDelete")}
                                variant="ghost"
                                onPress={onDelete}
                                style={{ borderRadius: radii.full }}
                            >
                                <BackspaceGlyph size={16} />
                            </IconButton>
                            <IconButton
                                testID={`${testID}-close`}
                                label={state.translate("conversation.emojiClose")}
                                variant="ghost"
                                onPress={onClose}
                                style={{ borderRadius: radii.full }}
                            >
                                <IconClose size={16} />
                            </IconButton>
                        </View>
                        {state.categories.length > 0 ? (
                            <ScrollView
                                horizontal
                                showsHorizontalScrollIndicator={false}
                                style={{ flexGrow: 0, height: 44, marginTop: spacing.xs }}
                                contentContainerStyle={{
                                    alignItems: "center",
                                    paddingHorizontal: spacing.lg,
                                    gap: spacing.xs,
                                }}
                                accessibilityLabel={state.translate(
                                    "conversation.emojiCategoriesLabel",
                                )}
                            >
                                {state.categories.map((tab) => {
                                    const active =
                                        state.query.trim() === "" &&
                                        state.activeCategory === tab.id;
                                    return (
                                        <Pressable
                                            key={String(tab.id)}
                                            testID={`${testID}-category-${String(tab.id)}`}
                                            accessibilityRole="button"
                                            accessibilityLabel={tab.label}
                                            accessibilityState={{ selected: active }}
                                            onPress={() => state.selectCategory(tab.id)}
                                            style={{
                                                width: 44,
                                                height: 44,
                                                alignItems: "center",
                                                justifyContent: "center",
                                                borderRadius: radii.full,
                                                backgroundColor: active
                                                    ? controlBackground("card", mode, "active")
                                                    : "transparent",
                                            }}
                                        >
                                            <Text
                                                allowFontScaling={false}
                                                style={{ fontSize: 22, lineHeight: 28 }}
                                            >
                                                {tab.glyph}
                                            </Text>
                                        </Pressable>
                                    );
                                })}
                            </ScrollView>
                        ) : (
                            <View style={{ height: 44, marginTop: spacing.xs }} />
                        )}
                        <View
                            style={{
                                paddingHorizontal: spacing.xl,
                                paddingTop: spacing.sm,
                                paddingBottom: spacing.xs,
                                minHeight: 26,
                            }}
                        >
                            <AppText
                                testID={`${testID}-section-label`}
                                variant="labelCaps"
                                tone="muted"
                            >
                                {state.sectionLabel}
                            </AppText>
                        </View>
                        <View style={{ flex: 1 }}>{content}</View>
                    </View>
                </View>
            </View>
        </KeyboardAvoidingView>
    );
}

export function EmojiSheet(props: EmojiSheetProps) {
    const { translate, locale } = useI18n();
    const state = useEmojiSheetState(props, translate, locale);
    const wasVisibleRef = useRef(false);
    useEffect(() => {
        if (props.visible) {
            wasVisibleRef.current = true;
            return;
        }
        if (!wasVisibleRef.current) return;
        wasVisibleRef.current = false;
        if (Platform.OS === "android") props.onClosed?.();
    }, [props.visible, props.onClosed]);
    return (
        <Modal
            visible={props.visible}
            transparent
            animationType="slide"
            statusBarTranslucent
            onRequestClose={props.onClose}
            onDismiss={props.onClosed}
        >
            {Platform.OS === "web" ? (
                <EmojiSheetWindow {...props} state={state} />
            ) : (
                <NativeSheetInsets>
                    <EmojiSheetWindow {...props} state={state} />
                </NativeSheetInsets>
            )}
        </Modal>
    );
}
