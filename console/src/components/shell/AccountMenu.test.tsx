import type { ReactNode } from "react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen } from "@testing-library/react";
import { MemoryRouter, useLocation } from "react-router-dom";
import { THEME_STORAGE_KEY, ThemeProvider } from "../../ui/theme";
import { AccountMenu } from "./AccountMenu";
import { ConsoleModeProvider } from "./mode";

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: { scope: "org", orgs: [] },
        signOut: () => undefined,
        canAdmin: true,
    }),
}));

function build(global = false, trigger?: ReactNode) {
    return render(
        <MemoryRouter>
            <ThemeProvider>
                <ConsoleModeProvider>
                    <AccountMenu
                        orgId="org_1"
                        orgName="Old Market"
                        onOpenShortcuts={() => undefined}
                        global={global}
                        trigger={trigger}
                    />
                </ConsoleModeProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function openMenu() {
    fireEvent.click(screen.getByRole("button", { name: "Account · Account menu" }));
}

beforeEach(() => {
    window.localStorage.removeItem(THEME_STORAGE_KEY);
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.style.colorScheme = "";
});

afterEach(() => {
    window.localStorage.removeItem(THEME_STORAGE_KEY);
    document.documentElement.removeAttribute("data-theme");
    document.documentElement.style.colorScheme = "";
});

function LocationProbe() {
    const location = useLocation();
    return <output data-testid="location">{location.pathname}</output>;
}

describe("account menu help", () => {
    it("navigates to the help screen from the organisation menu", () => {
        const onOpenShortcuts = vi.fn();
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/inicio"]}>
                <ThemeProvider>
                    <ConsoleModeProvider>
                        <AccountMenu
                            orgId="org_1"
                            orgName="Old Market"
                            onOpenShortcuts={onOpenShortcuts}
                        />
                        <LocationProbe />
                    </ConsoleModeProvider>
                </ThemeProvider>
            </MemoryRouter>,
        );
        openMenu();

        fireEvent.click(screen.getByRole("menuitem", { name: "Help" }));

        expect(screen.getByTestId("location")).toHaveTextContent("/orgs/org_1/ajuda");
        expect(onOpenShortcuts).not.toHaveBeenCalled();
    });
});

describe("account menu theme switch", () => {
    it("offers the target light theme in the organisation menu", () => {
        build();
        openMenu();

        expect(screen.getByRole("menuitem", { name: "Switch to Light" })).toBeInTheDocument();
    });

    it("offers the theme switch in the global menu", () => {
        build(true);
        openMenu();

        expect(screen.getByRole("menuitem", { name: "Switch to Light" })).toBeInTheDocument();
    });

    it("switches to light and persists it", () => {
        build();
        openMenu();
        fireEvent.click(screen.getByRole("menuitem", { name: "Switch to Light" }));

        expect(window.localStorage.getItem(THEME_STORAGE_KEY)).toBe("light");
        expect(document.documentElement).toHaveAttribute("data-theme", "light");

        openMenu();
        expect(screen.getByRole("menuitem", { name: "Switch to Dark" })).toBeInTheDocument();
    });

    it("replaces the default trigger when a trigger is given", () => {
        build(false, <button type="button">Account card</button>);

        expect(
            screen.queryByRole("button", { name: "Account · Account menu" }),
        ).not.toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Account card" }));

        expect(screen.getByRole("menuitem", { name: "Switch to Light" })).toBeInTheDocument();
    });
});
