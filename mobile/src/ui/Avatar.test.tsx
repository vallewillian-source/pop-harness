import "./testMocks";
import { fireEvent, screen } from "@testing-library/react-native";
import { StyleSheet } from "react-native";
import { Avatar, initialsFrom } from "./Avatar";
import { renderWithTheme } from "./testUtils";

describe("Avatar", () => {
    it("derives initials from the name", () => {
        expect(initialsFrom("Maria Silva")).toBe("MS");
        expect(initialsFrom("maria")).toBe("M");
        expect(initialsFrom("  ")).toBe("?");
    });

    it("renders a rounded square with initials and an accessible label", async () => {
        await renderWithTheme(<Avatar testID="avatar" name="Maria Silva" size={36} />);
        const node = screen.getByTestId("avatar");
        expect(node.props.accessibilityRole).toBe("image");
        expect(node.props.accessibilityLabel).toBe("Maria Silva");
        expect(screen.getByText("MS")).toBeTruthy();
        const style = StyleSheet.flatten(node.props.style);
        expect(style.borderRadius).toBe(10);
        expect(style.borderWidth).toBe(2);
    });

    it("renders the platform image source with uri and headers", async () => {
        await renderWithTheme(
            <Avatar
                testID="avatar"
                name="Ana Souza"
                imageSource={{
                    uri: "blob:https://app.local/avatar",
                    headers: { Authorization: "Bearer token" },
                }}
            />,
        );
        const image = screen.getByTestId("avatar-image");
        expect(image.props.source).toEqual({
            uri: "blob:https://app.local/avatar",
            headers: { Authorization: "Bearer token" },
        });
        expect(screen.queryByText("AS")).toBeNull();
    });

    it("falls back to initials when the image fails and shows status dot", async () => {
        await renderWithTheme(
            <Avatar
                testID="avatar"
                name="Pedro Lima"
                status="active"
                imageSource={{ uri: "https://files.local/missing.png" }}
            />,
            "light",
        );
        await fireEvent(screen.getByTestId("avatar-image"), "error");
        expect(screen.getByText("PL")).toBeTruthy();
        const dot = screen.getByTestId("avatar-status");
        expect(StyleSheet.flatten(dot.props.style).backgroundColor).toBe("#1f7a4a");
    });
});
