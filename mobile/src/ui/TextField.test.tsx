import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { Card } from "./Card";
import { TextField } from "./TextField";
import { flattenedStyle, outlineWidth, positiveBorderWidths } from "./testStyles";
import { renderWithTheme } from "./testUtils";

describe("TextField", () => {
    it("renders the label, hint and editable value with the placeholder token and no border", async () => {
        const onChangeText = jest.fn();
        await renderWithTheme(
            <TextField
                testID="email"
                label="E-mail"
                required
                hint="Used to sign in"
                placeholder="name@example.com"
                value="ana@example.com"
                onChangeText={onChangeText}
            />,
        );
        const input = screen.getByTestId("email-input");
        expect(input.props.accessibilityLabel).toBe("E-mail");
        expect(input.props.accessibilityHint).toBe("Used to sign in");
        expect(input.props.value).toBe("ana@example.com");
        expect(input.props.editable).toBe(true);
        expect(input.props.placeholderTextColor).toBe("#9aa3ab");
        expect(input.props.selectionColor).toBe("#f5a623");
        expect(input.props.cursorColor).toBe("#f5a623");
        expect(flattenedStyle(input.props.style).outlineWidth).toBe(0);
        expect(screen.getByText("E-mail")).toBeTruthy();
        expect(screen.getByText("*")).toBeTruthy();
        expect(screen.getByTestId("email-hint").props.children).toBe("Used to sign in");
        const box = screen.getByTestId("email-box");
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#212529");
        expect(positiveBorderWidths(box.props.style)).toEqual([]);
        expect(outlineWidth(box.props.style)).toBe(0);
        await fireEvent.changeText(input, "bia@example.com");
        expect(onChangeText).toHaveBeenCalledWith("bia@example.com");
    });

    it("hides the visible label with hideLabel and keeps the accessible name without a dangling reference", async () => {
        await renderWithTheme(
            <TextField
                testID="search"
                label="Search conversations"
                hideLabel
                required
                accessibilityLabel="Search"
                value=""
                onChangeText={jest.fn()}
            />,
        );
        const input = screen.getByTestId("search-input");
        expect(screen.queryByText("Search conversations")).toBeNull();
        expect(screen.queryByText("*")).toBeNull();
        expect(input.props.accessibilityLabel).toBe("Search");
        expect(input.props.accessibilityLabelledBy).toBeUndefined();
    });

    it("falls back to the label as accessible name when hideLabel has no accessibilityLabel", async () => {
        await renderWithTheme(
            <TextField
                testID="search"
                label="Search conversations"
                hideLabel
                value=""
                onChangeText={jest.fn()}
            />,
        );
        const input = screen.getByTestId("search-input");
        expect(screen.queryByText("Search conversations")).toBeNull();
        expect(input.props.accessibilityLabel).toBe("Search conversations");
        expect(input.props.accessibilityLabelledBy).toBeUndefined();
    });

    it("keeps the label reference by default", async () => {
        await renderWithTheme(
            <TextField testID="search" label="Search conversations" value="" onChangeText={jest.fn()} />,
        );
        const input = screen.getByTestId("search-input");
        expect(screen.getByText("Search conversations")).toBeTruthy();
        expect(input.props.accessibilityLabelledBy).toBeTruthy();
    });

    it("uses the muted strong placeholder in the light theme", async () => {
        await renderWithTheme(
            <TextField testID="email" label="E-mail" value="" onChangeText={jest.fn()} />,
            "light",
        );
        expect(screen.getByTestId("email-input").props.placeholderTextColor).toBe("#3c434a");
        expect(flattenedStyle(screen.getByTestId("email-box").props.style).backgroundColor).toBe(
            "#c2cad2",
        );
    });

    it("shows the error state with the danger fill, icon and message without a border", async () => {
        await renderWithTheme(
            <TextField
                testID="email"
                label="E-mail"
                value="bad"
                onChangeText={jest.fn()}
                error="Enter a valid e-mail"
            />,
        );
        expect(screen.getByTestId("email-error").props.children).toBe("Enter a valid e-mail");
        const input = screen.getByTestId("email-input");
        expect(input.props.accessibilityHint).toBe("Enter a valid e-mail");
        const box = screen.getByTestId("email-box");
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#2f1f20");
        expect(positiveBorderWidths(box.props.style)).toEqual([]);
        expect(outlineWidth(box.props.style)).toBe(0);
    });

    it("raises the fill on focus, colors label and cursor, and shows the outline only on keyboard focus", async () => {
        await renderWithTheme(
            <TextField testID="name" label="Name" value="" onChangeText={jest.fn()} />,
        );
        const input = screen.getByTestId("name-input");
        const box = screen.getByTestId("name-box");
        await fireEvent(input, "focus");
        const focused = flattenedStyle(box.props.style);
        expect(focused.backgroundColor).toBe("#2a2f34");
        expect(focused.outlineWidth).toBe(2);
        expect(focused.outlineColor).toBe("#f5a623");
        expect(focused.outlineOffset).toBe(2);
        expect(positiveBorderWidths(box.props.style)).toEqual([]);
        expect(flattenedStyle(screen.getByText("Name").props.style).color).toBe("#f5a623");
        await fireEvent(input, "blur");
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#212529");
        expect(outlineWidth(box.props.style)).toBe(0);
        expect(flattenedStyle(screen.getByText("Name").props.style).color).toBe("#c0c7ce");
    });

    it("does not show the outline on tap focus", async () => {
        await renderWithTheme(
            <TextField testID="name" label="Name" value="" onChangeText={jest.fn()} />,
        );
        const input = screen.getByTestId("name-input");
        const box = screen.getByTestId("name-box");
        await fireEvent(box, "touchStart");
        await fireEvent(input, "focus");
        expect(outlineWidth(box.props.style)).toBe(0);
        expect(positiveBorderWidths(box.props.style)).toEqual([]);
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#2a2f34");
    });

    it("reads the card plane tokens inside a card in both themes", async () => {
        await renderWithTheme(
            <Card>
                <TextField testID="name" label="Name" value="" onChangeText={jest.fn()} />
            </Card>,
        );
        const box = screen.getByTestId("name-box");
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#2a2f34");
        const input = screen.getByTestId("name-input");
        await fireEvent(input, "focus");
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#35393e");
        expect(flattenedStyle(screen.getByText("Name").props.style).color).toBe("#f5a623");
    });

    it("uses the light card plane tokens inside a card", async () => {
        await renderWithTheme(
            <Card>
                <TextField testID="name" label="Name" value="" onChangeText={jest.fn()} />
            </Card>,
            "light",
        );
        const box = screen.getByTestId("name-box");
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#ced5dc");
        const input = screen.getByTestId("name-input");
        await fireEvent(input, "focus");
        expect(flattenedStyle(box.props.style).backgroundColor).toBe("#bbc3cc");
        expect(flattenedStyle(screen.getByText("Name").props.style).color).toBe("#6e4806");
    });

    it("disables the input and shows the reason without a border or outline", async () => {
        await renderWithTheme(
            <TextField
                testID="locked"
                label="Locked"
                value="value"
                disabled
                disabledReason="Managed by the organization"
                onChangeText={jest.fn()}
            />,
        );
        const input = screen.getByTestId("locked-input");
        expect(input.props.editable).toBe(false);
        expect(input.props.accessibilityState).toEqual({ disabled: true });
        expect(screen.getByTestId("locked-reason").props.children).toBe(
            "Managed by the organization",
        );
        const box = screen.getByTestId("locked-box");
        expect(flattenedStyle(box.props.style).opacity).toBe(0.4);
        expect(positiveBorderWidths(box.props.style)).toEqual([]);
        expect(outlineWidth(box.props.style)).toBe(0);
    });
});
