jest.mock("@console/platform", () =>
    jest.requireActual("../../platform/testPlatform").createMockPlatformModule(),
);

import "../../ui/testMocks";
import { fireEvent, render, screen, within } from "@testing-library/react-native";
import { GestureHandlerRootView } from "react-native-gesture-handler";
import { I18nProvider, setLocale } from "../../i18n";
import { ThemeProvider } from "../../theme";
import { positiveBorderWidths } from "../../ui/testStyles";
import {
    LETTER_INDEX_BUBBLE_SIZE,
    LetterIndex,
    letterIndexAtY,
    letterSlotHeight,
} from "./LetterIndex";
import { LETTER_INDEX_LETTERS, letterCountMap } from "./contactListData";

function wrap(ui: React.ReactElement) {
    return render(
        <GestureHandlerRootView style={{ flex: 1 }}>
            <ThemeProvider>
                <I18nProvider>{ui}</I18nProvider>
            </ThemeProvider>
        </GestureHandlerRootView>,
    );
}

beforeEach(() => {
    setLocale("en-US");
});

describe("LetterIndex", () => {
    it("renders the full A to Z plus hash index and disables empty letters", async () => {
        const onSelectLetter = jest.fn();
        await wrap(
            <LetterIndex
                letters={[
                    { letter: "A", count: 2, offset: 0 },
                    { letter: "M", count: 1, offset: 2 },
                    { letter: "#", count: 1, offset: 3 },
                ]}
                onSelectLetter={onSelectLetter}
            />,
        );
        expect(screen.getByTestId("letter-index-strip")).toBeTruthy();
        for (const letter of LETTER_INDEX_LETTERS) {
            expect(screen.getByTestId(`letter-index-${letter}`)).toBeTruthy();
        }
        expect(screen.getByTestId("letter-index-#").props.accessibilityLabel).toBe("Jump to numbers and symbols, 1 contact");
        const a = screen.getByTestId("letter-index-A");
        expect(a.props.accessibilityLabel).toBe("Jump to A, 2 contacts");
        expect(a.props.accessibilityState).toEqual({ disabled: false, selected: false });
        const b = screen.getByTestId("letter-index-B");
        expect(b.props.accessibilityState).toEqual({ disabled: true, selected: false });
        expect(b.props.accessibilityLabel).toBe("B");
        const flattened = b.props.style;
        expect(Array.isArray(flattened) ? flattened : [flattened]).toEqual(
            expect.arrayContaining([expect.objectContaining({ opacity: 0.35 })]),
        );
        await fireEvent.press(a);
        expect(onSelectLetter).toHaveBeenCalledTimes(1);
        expect(onSelectLetter).toHaveBeenCalledWith("A");
        const bubble = screen.getByTestId("letter-index-bubble");
        expect(within(bubble).getByText("A")).toBeTruthy();
        await fireEvent.press(b);
        expect(onSelectLetter).toHaveBeenCalledTimes(1);
        expect(positiveBorderWidths(screen.getByTestId("letter-index").props.style)).toEqual([]);
        expect(positiveBorderWidths(bubble.props.style)).toEqual([]);
    });

    it("offers full-size targets when the strip would clip on a short screen", async () => {
        const onSelectLetter = jest.fn();
        await wrap(
            <LetterIndex
                currentLetter="A"
                letters={[{ letter: "A", count: 1, offset: 0 }, { letter: "#", count: 1, offset: 1 }]}
                onSelectLetter={onSelectLetter}
            />,
        );
        await fireEvent(screen.getByTestId("letter-index"), "layout", {
            nativeEvent: { layout: { height: 280 } },
        });
        expect(screen.queryByTestId("letter-index-strip")).toBeNull();
        await fireEvent.press(screen.getByTestId("letter-index-open"));
        expect(screen.getByTestId("letter-grid-A").props.accessibilityState.selected).toBe(true);
        const hash = screen.getByTestId("letter-grid-#");
        expect(hash.props.style).toMatchObject({ width: 44, height: 44 });
        await fireEvent.press(hash);
        expect(onSelectLetter).toHaveBeenCalledWith("#");
    });

    it("shows a 48 dp bubble with the selected letter", async () => {
        const onSelectLetter = jest.fn();
        await wrap(
            <LetterIndex
                letters={[{ letter: "M", count: 1, offset: 0 }]}
                onSelectLetter={onSelectLetter}
            />,
        );
        await fireEvent.press(screen.getByTestId("letter-index-M"));
        const bubble = screen.getByTestId("letter-index-bubble");
        const style = Array.isArray(bubble.props.style)
            ? Object.assign({}, ...bubble.props.style)
            : bubble.props.style;
        expect(style.width).toBe(LETTER_INDEX_BUBBLE_SIZE);
        expect(style.height).toBe(LETTER_INDEX_BUBBLE_SIZE);
        expect(within(bubble).getByText("M")).toBeTruthy();
        expect(onSelectLetter).toHaveBeenCalledWith("M");
    });

    it("maps drag positions to enabled letters only", () => {
        const counts = letterCountMap([
            { letter: "A", count: 2, offset: 0 },
            { letter: "C", count: 4, offset: 2 },
        ]);
        expect(letterIndexAtY(counts, 0, 16)).toBeNull();
        expect(letterIndexAtY(counts, 16, 16)).toEqual({ letter: "A", index: 1, count: 2 });
        expect(letterIndexAtY(counts, 32, 16)).toBeNull();
        expect(letterIndexAtY(counts, 48, 16)).toEqual({ letter: "C", index: 3, count: 4 });
        expect(letterIndexAtY(counts, -1, 16)).toBeNull();
        expect(letterIndexAtY(counts, 16 * 27, 16)).toBeNull();
        expect(letterIndexAtY(counts, 10, 0)).toBeNull();
        expect(letterSlotHeight(0, 27)).toBe(16);
        expect(letterSlotHeight(460, 27)).toBe(17);
        expect(letterSlotHeight(200, 27)).toBe(12);
        expect(letterSlotHeight(1000, 27)).toBe(22);
    });
});
