jest.mock("@console/platform", () =>
    jest.requireActual("../../../platform/testPlatform").createMockPlatformModule(),
);

import "../../../ui/testMocks";
import type { ReactElement } from "react";
import { act, fireEvent, render, screen, waitFor } from "@testing-library/react-native";
import { Platform } from "react-native";
import { platform } from "@console/platform";
import type { Emoji, EmojiDataset } from "@console/components/emoji/emojiData";
import { I18nProvider, setLocale, translate } from "../../../i18n";
import { ThemeProvider } from "../../../theme";
import { EmojiSheet, type EmojiSheetProps } from "./EmojiSheet";
import { RECENTS_STORAGE_KEY } from "./useMobileRecentEmojis";

function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/\p{M}/gu, "")
        .toLowerCase();
}

function makeEmoji(input: {
    hexcode: string;
    unicode: string;
    label: string;
    labelPt: string;
    group?: number;
    order: number;
    shortcode?: string;
    tags?: string[];
}): Emoji {
    const codes = input.shortcode === undefined ? [] : [input.shortcode];
    return {
        hexcode: input.hexcode,
        label: input.label,
        labelPt: input.labelPt,
        unicode: input.unicode,
        group: input.group ?? 0,
        order: input.order,
        tags: input.tags ?? [],
        skins: [],
        search: normalize(
            [input.label, input.labelPt, ...(input.tags ?? []), ...codes].join(" "),
        ),
        shortcode: input.shortcode ?? "",
    };
}

function makeDataset(emojis: Emoji[]): EmojiDataset {
    return {
        emojis,
        groups: [
            { key: "smileys-emotion", label: "smileys & emotion", labelPt: "carinhas", order: 0 },
            { key: "people-body", label: "people & body", labelPt: "pessoas", order: 1 },
        ],
        byHexcode: new Map(emojis.map((emoji) => [emoji.hexcode, emoji])),
    };
}

const FIXTURE_EMOJIS = [
    makeEmoji({
        hexcode: "1F44D",
        unicode: "👍",
        label: "thumbs up",
        labelPt: "polegar",
        group: 1,
        order: 1,
        shortcode: "thumbsup",
        tags: ["hand"],
    }),
    makeEmoji({
        hexcode: "1F600",
        unicode: "😀",
        label: "grinning face",
        labelPt: "sorriso aberto",
        group: 0,
        order: 2,
        shortcode: "grinning",
        tags: ["smile"],
    }),
    makeEmoji({
        hexcode: "1F972",
        unicode: "🥲",
        label: "smiling face with tear",
        labelPt: "rosto triste",
        group: 0,
        order: 3,
        shortcode: "smilingtear",
    }),
];
const FIXTURE = makeDataset(FIXTURE_EMOJIS);

function wrap(ui: ReactElement) {
    return (
        <ThemeProvider>
            <I18nProvider>{ui}</I18nProvider>
        </ThemeProvider>
    );
}

function sheetProps(overrides: Partial<EmojiSheetProps> = {}): EmojiSheetProps {
    return {
        visible: true,
        onClose: jest.fn(),
        onSelect: jest.fn(),
        onDelete: jest.fn(),
        testID: "emoji-sheet",
        loadDataset: jest.fn(async () => FIXTURE),
        ...overrides,
    };
}

const originalOS = Platform.OS;
const originalVersion = Platform.Version;

beforeEach(() => {
    setLocale("en-US");
    platform().storage.removeItem(RECENTS_STORAGE_KEY);
});

afterEach(() => {
    Object.defineProperty(Platform, "OS", { value: originalOS, configurable: true });
    Object.defineProperty(Platform, "Version", {
        value: originalVersion,
        configurable: true,
    });
});

describe("EmojiSheet", () => {
    it("does not load the dataset before the first open and focuses search only once", async () => {
        const loadDataset = jest.fn(async () => FIXTURE);
        const props = sheetProps({ visible: false, loadDataset });
        const view = await render(wrap(<EmojiSheet {...props} />));
        expect(loadDataset).not.toHaveBeenCalled();
        await view.rerender(wrap(<EmojiSheet {...props} visible />));
        expect(loadDataset).toHaveBeenCalledTimes(1);
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        expect(screen.getByTestId("emoji-sheet-search-input").props.autoFocus).toBe(true);
        await view.rerender(wrap(<EmojiSheet {...props} visible={false} />));
        await waitFor(() => expect(screen.queryByTestId("emoji-sheet")).toBeNull());
        await view.rerender(wrap(<EmojiSheet {...props} visible />));
        expect(loadDataset).toHaveBeenCalledTimes(1);
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        expect(screen.getByTestId("emoji-sheet-search-input").props.autoFocus).toBe(false);
    });

    it("reports closure only after the modal dismisses on web", async () => {
        Object.defineProperty(Platform, "OS", { value: "web", configurable: true });
        const onClosed = jest.fn();
        const props = sheetProps({ onClosed });
        const view = await render(wrap(<EmojiSheet {...props} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        const modal = view.container.queryAll(
            (node) => node.props.onDismiss === onClosed,
        )[0];
        expect(modal).toBeTruthy();
        await view.rerender(wrap(<EmojiSheet {...props} visible={false} />));
        await waitFor(() => expect(screen.queryByTestId("emoji-sheet")).toBeNull());
        expect(onClosed).not.toHaveBeenCalled();
        await act(async () => {
            modal?.props.onDismiss();
        });
        expect(onClosed).toHaveBeenCalledTimes(1);
    });

    it("reports closure after the modal unmounts on Android", async () => {
        Object.defineProperty(Platform, "OS", { value: "android", configurable: true });
        const onClosed = jest.fn();
        const props = sheetProps({ onClosed });
        const view = await render(wrap(<EmojiSheet {...props} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        expect(onClosed).not.toHaveBeenCalled();
        await view.rerender(wrap(<EmojiSheet {...props} visible={false} />));
        await waitFor(() => expect(screen.queryByTestId("emoji-sheet")).toBeNull());
        await waitFor(() => expect(onClosed).toHaveBeenCalledTimes(1));
    });

    it("does not report closure when it was never open", async () => {
        Object.defineProperty(Platform, "OS", { value: "android", configurable: true });
        const onClosed = jest.fn();
        await render(wrap(<EmojiSheet {...sheetProps({ visible: false, onClosed })} />));
        expect(onClosed).not.toHaveBeenCalled();
    });

    it("shows loading while the dataset is pending", async () => {
        let resolveDataset: (value: EmojiDataset) => void = () => undefined;
        const loadDataset = jest.fn(
            () =>
                new Promise<EmojiDataset>((resolve) => {
                    resolveDataset = resolve;
                }),
        );
        await render(wrap(<EmojiSheet {...sheetProps({ loadDataset })} />));
        expect(screen.getByTestId("emoji-sheet-loading")).toBeTruthy();
        expect(screen.getByText(translate("conversation.emojiLoading"))).toBeTruthy();
        await act(async () => {
            resolveDataset(FIXTURE);
        });
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
    });

    it("shows the load error and retries", async () => {
        const loadDataset = jest
            .fn<Promise<EmojiDataset>, []>()
            .mockRejectedValueOnce(new Error("boom"))
            .mockResolvedValueOnce(FIXTURE);
        await render(wrap(<EmojiSheet {...sheetProps({ loadDataset })} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-error")).toBeTruthy());
        expect(screen.getByText(translate("conversation.emojiLoadError"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("emoji-sheet-retry"));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        expect(loadDataset).toHaveBeenCalledTimes(2);
    });

    it("searches in English and Portuguese by name and shortcode", async () => {
        await render(wrap(<EmojiSheet {...sheetProps()} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        const input = screen.getByTestId("emoji-sheet-search-input");
        await fireEvent.changeText(input, "polegar");
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D")).toBeTruthy();
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D").props.accessibilityLabel).toBe(
            "thumbs up",
        );
        await fireEvent.changeText(input, "thumbsup");
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D")).toBeTruthy();
        await fireEvent.changeText(input, "thumbs up");
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D")).toBeTruthy();
        await act(async () => setLocale("pt-BR"));
        await fireEvent.changeText(input, "grinning");
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F600").props.accessibilityLabel).toBe(
            "sorriso aberto",
        );
        await fireEvent.changeText(input, "polegar");
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D").props.accessibilityLabel).toBe(
            "polegar",
        );
    });

    it("searches the real Console emoji dataset in both languages and by shortcode", async () => {
        type RawEmoji = {
            hexcode: string;
            label: string;
            unicode: string;
            group?: number;
            order: number;
            tags?: string[];
        };
        const english = require("emojibase-data/en/compact.json") as RawEmoji[];
        const portuguese = require("emojibase-data/pt/compact.json") as Array<{
            hexcode: string;
            label: string;
            tags?: string[];
        }>;
        const codes = require("emojibase-data/en/shortcodes/emojibase.json") as Record<
            string,
            string | string[]
        >;
        const raw = english.find((emoji) => emoji.hexcode === "1F44D");
        const local = portuguese.find((emoji) => emoji.hexcode === "1F44D");
        expect(raw).toBeTruthy();
        expect(local).toBeTruthy();
        const rawCodes = codes["1F44D"] ?? [];
        const codeList = Array.isArray(rawCodes) ? rawCodes : [rawCodes];
        const alphabetic = codeList.filter((code) => /^[a-z]/.test(code));
        const shortcode = (alphabetic.length > 0 ? alphabetic : codeList).sort(
            (left, right) => right.length - left.length,
        )[0];
        const real = makeEmoji({
            hexcode: raw!.hexcode,
            unicode: raw!.unicode,
            label: raw!.label,
            labelPt: local!.label,
            group: raw!.group ?? 1,
            order: raw!.order,
            shortcode,
            tags: [...(raw!.tags ?? []), ...(local!.tags ?? [])],
        });
        await render(
            wrap(
                <EmojiSheet
                    {...sheetProps({ loadDataset: jest.fn(async () => makeDataset([real])) })}
                />,
            ),
        );
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        const input = screen.getByTestId("emoji-sheet-search-input");
        await fireEvent.changeText(input, local!.label.split(/\s+/)[0]!);
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D")).toBeTruthy();
        await fireEvent.changeText(input, raw!.label);
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D")).toBeTruthy();
        await fireEvent.changeText(input, "thumbsup");
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D")).toBeTruthy();
    });

    it("shows the no results state and clears the search", async () => {
        await render(wrap(<EmojiSheet {...sheetProps()} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        await fireEvent.changeText(screen.getByTestId("emoji-sheet-search-input"), "zzzzzz");
        expect(screen.getByTestId("emoji-sheet-no-results")).toBeTruthy();
        expect(screen.getByText(translate("conversation.emojiNoResults"))).toBeTruthy();
        await fireEvent.press(screen.getByTestId("emoji-sheet-clear-search"));
        expect(screen.queryByTestId("emoji-sheet-no-results")).toBeNull();
        expect(screen.getByTestId("emoji-sheet-section-label").props.children).toBe(
            translate("conversation.emojiRecents"),
        );
    });

    it("shows the default recents, records picks and keeps the modal open", async () => {
        const onSelect = jest.fn();
        const onClose = jest.fn();
        await render(wrap(<EmojiSheet {...sheetProps({ onSelect, onClose })} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        expect(screen.getByTestId("emoji-sheet-grid-cell-recent-0-👍").props.accessibilityLabel).toBe(
            "thumbs up",
        );
        expect(screen.getByTestId("emoji-sheet-grid-cell-recent-2-😂")).toBeTruthy();
        await fireEvent.press(screen.getByTestId("emoji-sheet-grid-cell-recent-2-😂"));
        expect(onSelect).toHaveBeenCalledWith("😂");
        expect(onClose).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("emoji-sheet-category-1"));
        await fireEvent.press(screen.getByTestId("emoji-sheet-category-recents"));
        expect(screen.getByTestId("emoji-sheet-grid-cell-recent-0-😂")).toBeTruthy();
    });

    it("switches categories and filters the grid", async () => {
        await render(wrap(<EmojiSheet {...sheetProps()} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("emoji-sheet-category-0"));
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F600")).toBeTruthy();
        expect(screen.queryByTestId("emoji-sheet-grid-cell-1F44D")).toBeNull();
        expect(screen.getByTestId("emoji-sheet-section-label").props.children).toBe(
            "smileys & emotion",
        );
        await fireEvent.press(screen.getByTestId("emoji-sheet-category-1"));
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F44D")).toBeTruthy();
    });

    it("calls delete without closing and closes by button, backdrop and system back", async () => {
        const onClose = jest.fn();
        const onDelete = jest.fn();
        const view = await render(wrap(<EmojiSheet {...sheetProps({ onClose, onDelete })} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("emoji-sheet-delete"));
        expect(onDelete).toHaveBeenCalledTimes(1);
        expect(onClose).not.toHaveBeenCalled();
        await fireEvent.press(screen.getByTestId("emoji-sheet-close"));
        expect(onClose).toHaveBeenCalledTimes(1);
        await fireEvent.press(
            screen.getByTestId("emoji-sheet-backdrop", { includeHiddenElements: true }),
        );
        expect(onClose).toHaveBeenCalledTimes(2);
        const modal = view.container.queryAll(
            (node) => node.props.onRequestClose === onClose,
        )[0];
        expect(modal).toBeTruthy();
        await act(async () => {
            modal?.props.onRequestClose();
        });
        expect(onClose).toHaveBeenCalledTimes(3);
    });

    it("hides emojis the running Android version cannot draw", async () => {
        Object.defineProperty(Platform, "OS", { value: "android", configurable: true });
        Object.defineProperty(Platform, "Version", { value: 29, configurable: true });
        await render(wrap(<EmojiSheet {...sheetProps()} />));
        await waitFor(() => expect(screen.getByTestId("emoji-sheet-category-0")).toBeTruthy());
        await fireEvent.press(screen.getByTestId("emoji-sheet-category-0"));
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F600")).toBeTruthy();
        expect(screen.queryByTestId("emoji-sheet-grid-cell-1F972")).toBeNull();
        Object.defineProperty(Platform, "Version", { value: 30, configurable: true });
        await fireEvent.press(screen.getByTestId("emoji-sheet-category-1"));
        await fireEvent.press(screen.getByTestId("emoji-sheet-category-0"));
        expect(screen.getByTestId("emoji-sheet-grid-cell-1F972")).toBeTruthy();
    });
});
