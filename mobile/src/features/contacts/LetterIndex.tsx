import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Pressable, View } from "react-native";
import { GestureDetector, usePanGesture } from "react-native-gesture-handler";
import type { ContactLetterRef } from "@console/contacts/contactIndex";
import { useI18n } from "../../i18n";
import { radii, spacing, useTheme } from "../../theme";
import { AppText, Sheet } from "../../ui";
import { LETTER_INDEX_LETTERS, letterCountMap } from "./contactListData";

export const LETTER_INDEX_BUBBLE_SIZE = 48;
export const LETTER_INDEX_MIN_SLOT = 12;
export const LETTER_INDEX_MAX_SLOT = 22;
export const LETTER_INDEX_DEFAULT_HEIGHT = 460;
export const LETTER_INDEX_STRIP_WIDTH = 44;

export type LetterIndexProps = {
    currentLetter?: string;
    letters: readonly ContactLetterRef[];
    onSelectLetter: (letter: string) => void;
    testID?: string;
};

export type LetterIndexHit = {
    letter: string;
    index: number;
    count: number;
};

export function letterSlotHeight(height: number, count: number): number {
    if (count <= 0) return LETTER_INDEX_MIN_SLOT;
    if (!Number.isFinite(height) || height <= 0) return 16;
    return Math.max(
        LETTER_INDEX_MIN_SLOT,
        Math.min(LETTER_INDEX_MAX_SLOT, Math.floor(height / count)),
    );
}

export function letterIndexAtY(
    counts: ReadonlyMap<string, number>,
    y: number,
    slotHeight: number,
): LetterIndexHit | null {
    if (!Number.isFinite(slotHeight) || slotHeight <= 0) return null;
    if (!Number.isFinite(y) || y < 0) return null;
    const index = Math.floor(y / slotHeight);
    if (index < 0 || index >= LETTER_INDEX_LETTERS.length) return null;
    const letter = LETTER_INDEX_LETTERS[index];
    if (letter === undefined) return null;
    const count = counts.get(letter) ?? 0;
    if (count <= 0) return null;
    return { letter, index, count };
}

export function LetterIndex({ currentLetter, letters, onSelectLetter, testID }: LetterIndexProps) {
    const { translate: t } = useI18n();
    const { tokens, fontFamilies } = useTheme();
    const counts = useMemo(() => letterCountMap(letters), [letters]);
    const [containerHeight, setContainerHeight] = useState(0);
    const measuredHeight = containerHeight > 0 ? containerHeight : LETTER_INDEX_DEFAULT_HEIGHT;
    const [expanded, setExpanded] = useState(false);
    const stripHeight = measuredHeight - LETTER_INDEX_STRIP_WIDTH;
    const slot = letterSlotHeight(stripHeight, LETTER_INDEX_LETTERS.length);
    const totalHeight = slot * LETTER_INDEX_LETTERS.length;
    const [bubble, setBubble] = useState<{ letter: string; index: number } | null>(null);
    const lastDragLetter = useRef<string | null>(null);
    const pressTimer = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);

    useEffect(
        () => () => {
            if (pressTimer.current !== undefined) clearTimeout(pressTimer.current);
        },
        [],
    );

    const selectLetter = useCallback(
        (letter: string, index: number, fromPress: boolean) => {
            if ((counts.get(letter) ?? 0) <= 0) return;
            setBubble({ letter, index });
            onSelectLetter(letter);
            if (fromPress) {
                if (pressTimer.current !== undefined) clearTimeout(pressTimer.current);
                pressTimer.current = setTimeout(() => {
                    pressTimer.current = undefined;
                    setBubble(null);
                }, 600);
            }
        },
        [counts, onSelectLetter],
    );

    const dragTo = useCallback(
        (y: number) => {
            const hit = letterIndexAtY(counts, y, slot);
            if (hit === null) return;
            if (lastDragLetter.current === hit.letter) return;
            lastDragLetter.current = hit.letter;
            selectLetter(hit.letter, hit.index, false);
        },
        [counts, selectLetter, slot],
    );

    const pan = usePanGesture({
        runOnJS: true,
        minDistance: 4,
        onUpdate: (event) => {
            dragTo(event.y);
        },
        onFinalize: () => {
            lastDragLetter.current = null;
            setBubble(null);
        },
    });

    const bubbleTop = (() => {
        if (bubble === null) return 0;
        const centered = LETTER_INDEX_STRIP_WIDTH + (stripHeight - totalHeight) / 2;
        const raw = centered + bubble.index * slot + slot / 2 - LETTER_INDEX_BUBBLE_SIZE / 2;
        return Math.max(spacing.xs, Math.min(raw, measuredHeight - LETTER_INDEX_BUBBLE_SIZE - spacing.xs));
    })();

    const buttons = (grid: boolean) => LETTER_INDEX_LETTERS.map((letter, index) => {
        const count = counts.get(letter) ?? 0;
        const enabled = count > 0;
        const active = currentLetter === letter;
        const jump = letter === "#" ? t("contacts.jumpToOther") : t("contacts.jumpToLetter", { letter });
        return (
            <Pressable
                key={letter}
                testID={`letter-${grid ? "grid" : "index"}-${letter}`}
                accessibilityRole="button"
                accessibilityHint={t("contacts.indexHint")}
                accessibilityLabel={
                    enabled
                        ? `${jump}, ${t(
                              count === 1
                                  ? "contacts.letterCountOne"
                                  : "contacts.letterCountMany",
                              { count },
                          )}`
                        : letter === "#" ? t("contacts.otherCharacters") : letter
                }
                accessibilityState={{ disabled: !enabled, selected: active }}
                disabled={!enabled}
                onPress={() => {
                    setExpanded(false);
                    selectLetter(letter, index, true);
                }}
                style={{
                    width: LETTER_INDEX_STRIP_WIDTH,
                    height: grid ? LETTER_INDEX_STRIP_WIDTH : slot,
                    alignItems: "center",
                    justifyContent: "center",
                    backgroundColor: active ? tokens.popAccent : "transparent",
                    borderRadius: radii.item,
                    opacity: enabled ? 1 : 0.35,
                }}
            >
                <AppText
                    variant="labelMd"
                    style={{
                        fontFamily: fontFamilies.sansBold,
                        fontSize: grid ? 15 : 11,
                        lineHeight: grid ? 20 : slot,
                        color: active ? tokens.popAccentText : enabled
                            ? tokens.popTextSecondary
                            : tokens.popTextMuted,
                    }}
                >
                    {letter}
                </AppText>
            </Pressable>
        );
    });

    return (
        <View
            testID={testID ?? "letter-index"}
            pointerEvents="box-none"
            onLayout={(event) => setContainerHeight(event.nativeEvent.layout.height)}
            style={{
                position: "absolute",
                top: 0,
                right: 0,
                bottom: 0,
                width: 96,
                zIndex: 3,
                paddingTop: LETTER_INDEX_STRIP_WIDTH,
                alignItems: "flex-end",
                justifyContent: "center",
            }}
        >
            <Pressable
                testID="letter-index-open"
                accessibilityRole="button"
                accessibilityLabel={t("contacts.letterIndex")}
                accessibilityHint={t("contacts.indexHint")}
                onPress={() => setExpanded(true)}
                style={{
                    position: "absolute",
                    top: 0,
                    right: 0,
                    height: LETTER_INDEX_STRIP_WIDTH,
                    width: LETTER_INDEX_STRIP_WIDTH,
                    justifyContent: "center",
                    alignItems: "center",
                }}
            >
                <AppText variant="labelMd" tone="accentInk">A–Z</AppText>
            </Pressable>
            <Sheet
                visible={expanded}
                title={t("contacts.letterIndex")}
                description={t("contacts.indexHint")}
                closeLabel={t("contacts.closeDialog")}
                onClose={() => setExpanded(false)}
            >
                <View style={{ flexDirection: "row", flexWrap: "wrap", gap: spacing.xs }}>
                    {buttons(true)}
                </View>
            </Sheet>
            {stripHeight >= totalHeight && <GestureDetector gesture={pan}>
                <View
                    testID="letter-index-strip"
                    accessibilityLabel={t("contacts.letterIndex")}
                    style={{
                        width: LETTER_INDEX_STRIP_WIDTH,
                        height: totalHeight,
                        alignItems: "center",
                        justifyContent: "center",
                        borderRadius: radii.item,
                    }}
                >
                    {buttons(false)}
                </View>
            </GestureDetector>}
            {bubble === null ? null : (
                <View
                    testID="letter-index-bubble"
                    pointerEvents="none"
                    style={{
                        position: "absolute",
                        right: LETTER_INDEX_STRIP_WIDTH + spacing.md,
                        top: bubbleTop,
                        width: LETTER_INDEX_BUBBLE_SIZE,
                        height: LETTER_INDEX_BUBBLE_SIZE,
                        alignItems: "center",
                        justifyContent: "center",
                        borderRadius: LETTER_INDEX_BUBBLE_SIZE / 2,
                        backgroundColor: tokens.popAccent,
                    }}
                >
                    <AppText
                        variant="titleMd"
                        style={{
                            color: tokens.popAccentText,
                            fontFamily: fontFamilies.sansBold,
                        }}
                    >
                        {bubble.letter}
                    </AppText>
                </View>
            )}
        </View>
    );
}
