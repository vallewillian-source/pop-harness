import { useMemo } from "react";
import { FlatList, Pressable, Text, View } from "react-native";
import { radii, useTheme } from "../../../theme";

export type EmojiGridItem = {
    key: string;
    unicode: string;
    label: string;
};

export type EmojiGridProps = {
    items: readonly EmojiGridItem[];
    columns: number;
    cellSize: number;
    onSelect: (item: EmojiGridItem) => void;
    testID?: string;
};

export function gridColumnsForWidth(width: number): number {
    return width >= 360 ? 8 : 7;
}

export function gridCellSize(width: number, columns: number): number {
    return Math.max(44, Math.floor(width / Math.max(1, columns)));
}

export function emojiRows<T>(items: readonly T[], columns: number): T[][] {
    const step = Math.max(1, columns);
    const rows: T[][] = [];
    for (let index = 0; index < items.length; index += step) {
        rows.push(items.slice(index, index + step));
    }
    return rows;
}

export function EmojiGrid({
    items,
    columns,
    cellSize,
    onSelect,
    testID = "emoji-grid",
}: EmojiGridProps) {
    const { tokens } = useTheme();
    const rows = useMemo(() => emojiRows(items, columns), [items, columns]);
    return (
        <FlatList
            testID={testID}
            data={rows}
            keyExtractor={(row, index) => `${String(index)}-${row[0]?.key ?? ""}`}
            renderItem={({ item }) => (
                <View style={{ flexDirection: "row" }}>
                    {item.map((entry) => (
                        <Pressable
                            key={entry.key}
                            testID={`${testID}-cell-${entry.key}`}
                            accessibilityRole="button"
                            accessibilityLabel={entry.label}
                            onPress={() => onSelect(entry)}
                            style={({ pressed }) => ({
                                width: cellSize,
                                height: cellSize,
                                alignItems: "center",
                                justifyContent: "center",
                                borderRadius: radii.full,
                                backgroundColor: pressed
                                    ? tokens.popSurfaceHover
                                    : "transparent",
                            })}
                        >
                            <Text
                                allowFontScaling={false}
                                style={{ fontSize: 24, lineHeight: 30 }}
                            >
                                {entry.unicode}
                            </Text>
                        </Pressable>
                    ))}
                </View>
            )}
            getItemLayout={(_, index) => ({
                length: cellSize,
                offset: cellSize * index,
                index,
            })}
            initialNumToRender={4}
            maxToRenderPerBatch={4}
            windowSize={2}
            showsVerticalScrollIndicator={false}
            keyboardShouldPersistTaps="handled"
            style={{ flex: 1 }}
        />
    );
}
