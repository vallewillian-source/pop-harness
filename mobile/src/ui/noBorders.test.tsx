import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { Button } from "./Button";
import { Card } from "./Card";
import { IconClose } from "../icons";
import { IconButton } from "./IconButton";
import { ListRow } from "./ListRow";
import { Sheet } from "./Sheet";
import { Surface, type SurfaceTone } from "./Surface";
import { TextField } from "./TextField";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

function expectNoBorder(node: { props: { style?: unknown } }, expectedOutline = 0): void {
    expect(positiveBorderWidths(node.props.style)).toEqual([]);
    expect(outlineWidth(node.props.style)).toBe(expectedOutline);
}

function pressEvent() {
    return {
        nativeEvent: {
            locationX: 4,
            locationY: 4,
            pageX: 4,
            pageY: 4,
            target: 1,
            timestamp: Date.now(),
            touches: [],
            changedTouches: [],
        },
        currentTarget: 1,
        persist: () => undefined,
    };
}

async function holdPress(node: ReturnType<typeof screen.getByTestId>): Promise<void> {
    await fireEvent(node, "responderGrant", pressEvent());
}

async function releasePress(node: ReturnType<typeof screen.getByTestId>): Promise<void> {
    await fireEvent(node, "responderRelease", pressEvent());
}

describe("base components without outlines", () => {
    it("keeps buttons free of borders in resting, pressed, focus, disabled and loading states", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <>
                <Button testID="rest" variant="subtle" onPress={onPress}>
                    Rest
                </Button>
                <Button testID="primary" variant="primary" onPress={onPress}>
                    Primary
                </Button>
                <Button testID="secondary" variant="secondary" onPress={onPress}>
                    Secondary
                </Button>
                <Button testID="ghost" variant="ghost" onPress={onPress}>
                    Ghost
                </Button>
                <Button testID="danger" variant="danger" onPress={onPress}>
                    Danger
                </Button>
                <Button testID="disabled" disabled onPress={onPress}>
                    Disabled
                </Button>
                <Button testID="loading" loading onPress={onPress}>
                    Loading
                </Button>
            </>,
        );
        for (const id of ["rest", "primary", "secondary", "ghost", "danger", "disabled", "loading"]) {
            expectNoBorder(screen.getByTestId(id));
        }
        const rest = screen.getByTestId("rest");
        await holdPress(rest);
        expect(flattenedStyle(rest.props.style).backgroundColor).toBe("#2a2f34");
        expectNoBorder(rest);
        await releasePress(rest);
        for (const id of ["rest", "primary", "secondary", "ghost", "danger"]) {
            const node = screen.getByTestId(id);
            await holdPress(node);
            expectNoBorder(node);
            await releasePress(node);
            await fireEvent(node, "pressIn");
            await fireEvent(node, "focus");
            expectNoBorder(node);
            await fireEvent(node, "blur");
        }
        await fireEvent(rest, "focus");
        expectNoBorder(rest, 2);
    });

    it("keeps icon buttons free of borders in resting, pressed, focus, disabled and loading states", async () => {
        const onPress = jest.fn();
        await renderWithTheme(
            <>
                <IconButton testID="subtle" label="Subtle" variant="subtle" onPress={onPress}>
                    <IconClose size={16} />
                </IconButton>
                <IconButton testID="danger" label="Danger" variant="danger" onPress={onPress}>
                    <IconClose size={16} />
                </IconButton>
                <IconButton testID="ghost" label="Ghost" variant="ghost" onPress={onPress}>
                    <IconClose size={16} />
                </IconButton>
                <IconButton testID="disabled" label="Disabled" disabled onPress={onPress}>
                    <IconClose size={16} />
                </IconButton>
                <IconButton testID="loading" label="Loading" loading onPress={onPress}>
                    <IconClose size={16} />
                </IconButton>
            </>,
        );
        for (const id of ["subtle", "danger", "ghost", "disabled", "loading"]) {
            expectNoBorder(screen.getByTestId(id));
        }
        for (const id of ["subtle", "danger", "ghost"]) {
            const node = screen.getByTestId(id);
            await holdPress(node);
            expectNoBorder(node);
            await releasePress(node);
            await fireEvent(node, "pressIn");
            await fireEvent(node, "focus");
            expectNoBorder(node);
            await fireEvent(node, "blur");
        }
        const subtle = screen.getByTestId("subtle");
        await fireEvent(subtle, "focus");
        expectNoBorder(subtle, 2);
    });

    it("keeps list rows free of borders in resting, pressed, focus, selected and disabled states", async () => {
        await renderWithTheme(
            <>
                <ListRow testID="rest" title="Rest" onPress={jest.fn()} />
                <ListRow testID="row-selected" title="Selected" selected onPress={jest.fn()} />
                <ListRow testID="disabled" title="Disabled" disabled onPress={jest.fn()} />
                <ListRow testID="static" title="Static" />
            </>,
        );
        for (const id of ["rest", "row-selected", "disabled", "static"]) {
            expectNoBorder(screen.getByTestId(id));
        }
        const rest = screen.getByTestId("rest");
        await holdPress(rest);
        expectNoBorder(rest);
        await releasePress(rest);
        await fireEvent(rest, "pressIn");
        await fireEvent(rest, "focus");
        expectNoBorder(rest);
        await fireEvent(rest, "blur");
        await fireEvent(rest, "focus");
        expectNoBorder(rest, 2);
    });

    it("keeps every surface tone and card free of borders", async () => {
        const tones: SurfaceTone[] = [
            "canvas",
            "panel",
            "card",
            "raised",
            "glass",
            "info",
            "danger",
            "success",
            "warn",
        ];
        await renderWithTheme(
            <>
                {tones.map((tone) => (
                    <Surface key={tone} testID={`surface-${tone}`} tone={tone} />
                ))}
                <Card testID="card-static" />
                <Card testID="card-pressable" onPress={jest.fn()} />
                <Card testID="card-disabled" onPress={jest.fn()} disabled />
            </>,
        );
        for (const tone of tones) {
            expectNoBorder(screen.getByTestId(`surface-${tone}`));
        }
        for (const id of ["card-static", "card-pressable", "card-disabled"]) {
            expectNoBorder(screen.getByTestId(id));
        }
        const pressable = screen.getByTestId("card-pressable");
        await holdPress(pressable);
        expectNoBorder(pressable);
        await releasePress(pressable);
        await fireEvent(pressable, "pressIn");
        await fireEvent(pressable, "focus");
        expectNoBorder(pressable);
        await fireEvent(pressable, "blur");
        await fireEvent(pressable, "focus");
        expectNoBorder(pressable, 2);
    });

    it("keeps sheet surfaces and their controls free of borders", async () => {
        await renderWithTheme(
            <Sheet
                visible
                onClose={jest.fn()}
                title="Filters"
                testID="sheet"
                footer={<Button testID="apply">Apply</Button>}
            >
                <TextField testID="field" label="Query" value="" onChangeText={jest.fn()} />
            </Sheet>,
        );
        expectNoBorder(screen.getByTestId("sheet"));
        expectNoBorder(screen.getByTestId("field-box"));
        expectNoBorder(screen.getByTestId("apply"));
        const close = screen.getByTestId("sheet-close");
        expectNoBorder(close);
        await fireEvent(close, "pressIn");
        await fireEvent(close, "focus");
        expectNoBorder(close);
    });

    it("keeps text fields free of borders in resting, focus, error and disabled states", async () => {
        await renderWithTheme(
            <>
                <TextField testID="rest" label="Rest" value="" onChangeText={jest.fn()} />
                <TextField
                    testID="error"
                    label="Error"
                    value="bad"
                    error="Invalid"
                    onChangeText={jest.fn()}
                />
                <TextField
                    testID="disabled"
                    label="Disabled"
                    value="value"
                    disabled
                    onChangeText={jest.fn()}
                />
            </>,
        );
        for (const id of ["rest", "error", "disabled"]) {
            expectNoBorder(screen.getByTestId(`${id}-box`));
        }
        const restInput = screen.getByTestId("rest-input");
        const restBox = screen.getByTestId("rest-box");
        await fireEvent(restBox, "touchStart");
        await fireEvent(restInput, "focus");
        expectNoBorder(restBox);
        await fireEvent(restInput, "blur");
        await fireEvent(restInput, "focus");
        expectNoBorder(restBox, 2);
    });
});
