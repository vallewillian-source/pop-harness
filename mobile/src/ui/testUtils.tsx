import { render } from "@testing-library/react-native";
import { useEffect, type ReactElement } from "react";
import { ThemeProvider, useTheme, type ThemeMode } from "../theme";

function ModeSetter({ mode }: { mode: ThemeMode }) {
    const { setTheme } = useTheme();
    useEffect(() => {
        setTheme(mode);
    }, [mode, setTheme]);
    return null;
}

export function renderWithTheme(ui: ReactElement, mode: ThemeMode = "dark") {
    return render(
        <ThemeProvider>
            <ModeSetter mode={mode} />
            {ui}
        </ThemeProvider>,
    );
}
