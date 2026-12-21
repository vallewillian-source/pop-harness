import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { PasswordField } from "./PasswordField";
import { renderWithTheme } from "./testUtils";

describe("PasswordField", () => {
    it("starts hidden and toggles visibility with a labelled control", async () => {
        await renderWithTheme(
            <PasswordField testID="password" label="Password" value="secret" onChangeText={jest.fn()} />,
        );
        const input = screen.getByTestId("password-input");
        const toggle = screen.getByTestId("password-toggle");
        expect(input.props.secureTextEntry).toBe(true);
        expect(toggle.props.accessibilityLabel).toBe("Show password");
        expect(toggle.props.accessibilityRole).toBe("button");
        await fireEvent.press(toggle);
        expect(screen.getByTestId("password-input").props.secureTextEntry).toBe(false);
        expect(screen.getByTestId("password-toggle").props.accessibilityLabel).toBe("Hide password");
        await fireEvent.press(screen.getByTestId("password-toggle"));
        expect(screen.getByTestId("password-input").props.secureTextEntry).toBe(true);
    });

    it("accepts custom toggle labels and passes errors through", async () => {
        await renderWithTheme(
            <PasswordField
                testID="password"
                label="Password"
                value=""
                onChangeText={jest.fn()}
                error="Type at least 8 characters"
                showPasswordLabel="Reveal password"
                hidePasswordLabel="Conceal password"
            />,
        );
        expect(screen.getByTestId("password-error").props.children).toBe(
            "Type at least 8 characters",
        );
        expect(screen.getByTestId("password-toggle").props.accessibilityLabel).toBe("Reveal password");
    });

    it("disables the toggle when the field is disabled", async () => {
        await renderWithTheme(
            <PasswordField
                testID="password"
                label="Password"
                value="secret"
                disabled
                onChangeText={jest.fn()}
            />,
        );
        const toggle = screen.getByTestId("password-toggle");
        expect(toggle.props.accessibilityState).toEqual({ disabled: true, busy: false });
        await fireEvent.press(toggle);
        expect(screen.getByTestId("password-input").props.secureTextEntry).toBe(true);
    });
});
