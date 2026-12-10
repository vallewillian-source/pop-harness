import { beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter } from "react-router-dom";
import { GuardChangesProvider } from "../GuardChanges";
import { ConsoleModeProvider } from "./mode";
import { GlobalSearch } from "./GlobalSearch";

const ORGS = [
    { id: "org_1", name: "Clinica Aurora", slug: "clinica-aurora" },
    { id: "org_2", name: "Old Market", slug: "old-market" },
];

vi.mock("../../session/Session", () => ({
    useSession: () => ({
        session: {
            scope: "org",
            kind: "human",
            role: "manager",
            orgs: [],
        },
        canAdmin: true,
        signOut: () => undefined,
    }),
}));

const LABEL = "Search organizations, screens, and commands";

function build() {
    return render(
        <MemoryRouter initialEntries={["/orgs/org_1/inicio"]}>
            <ConsoleModeProvider>
                <GuardChangesProvider>
                    <GlobalSearch orgs={ORGS} orgId="org_1" variant="panel" />
                </GuardChangesProvider>
            </ConsoleModeProvider>
        </MemoryRouter>,
    );
}

function trigger() {
    return screen.getByRole("combobox", { name: LABEL });
}

function dialog() {
    return screen.getByRole("dialog", { name: LABEL });
}

async function openByFocus() {
    fireEvent.focus(trigger());
    return dialog();
}

async function openAndType(text: string) {
    const field = await openByFocus();
    const input = within(field).getByRole("combobox");
    fireEvent.change(input, { target: { value: text } });
    return { field, input };
}

beforeEach(() => {
    window.localStorage.setItem("poph-console.mode", "advanced");
    Object.defineProperty(navigator, "clipboard", {
        value: { writeText: vi.fn().mockResolvedValue(undefined) },
        configurable: true,
    });
});

describe("GlobalSearch command palette", () => {
    it("opens the dialog from the sidebar field and focuses the palette input", async () => {
        build();
        const field = await openByFocus();

        expect(field).toHaveAttribute("aria-modal", "true");
        const input = within(field).getByRole("combobox");
        await waitFor(() => expect(input).toHaveFocus());
    });

    it("closes on Escape and returns focus to the trigger without reopening", async () => {
        build();
        const field = await openByFocus();
        const input = within(field).getByRole("combobox");
        await waitFor(() => expect(input).toHaveFocus());

        fireEvent.keyDown(input, { key: "Escape" });

        await waitFor(() => expect(screen.queryByRole("dialog", { name: LABEL })).toBeNull());
        expect(trigger()).toHaveFocus();
        expect(screen.queryByRole("dialog", { name: LABEL })).toBeNull();
    });

    it("closes when the backdrop is clicked and returns focus to the trigger", async () => {
        build();
        await openByFocus();

        fireEvent.click(screen.getByTestId("search-palette-backdrop"));

        await waitFor(() => expect(screen.queryByRole("dialog", { name: LABEL })).toBeNull());
        expect(trigger()).toHaveFocus();
    });

    it("navigates with the arrow keys and runs the active option with Enter", async () => {
        const scroll = vi.spyOn(Element.prototype, "scrollIntoView");
        build();
        const { field, input } = await openAndType("poph");
        const options = within(field).getAllByRole("option");
        const list = within(field).getByRole("listbox");
        const first = options[0];
        const second = options[1];
        expect(first).toBeDefined();
        expect(second).toBeDefined();
        if (first === undefined || second === undefined) return;

        expect(input).toHaveAttribute("aria-expanded", "true");
        expect(input).toHaveAttribute("aria-controls", list.id);
        expect(input).toHaveAttribute("aria-activedescendant", first.id);

        fireEvent.keyDown(input, { key: "ArrowDown" });

        expect(input).toHaveAttribute("aria-activedescendant", second.id);
        expect(second).toHaveAttribute("aria-selected", "true");
        expect(scroll).toHaveBeenCalled();

        fireEvent.keyDown(input, { key: "Enter" });

        expect(navigator.clipboard.writeText).toHaveBeenCalledWith("poph org list");
        expect(await screen.findByText("Command copied: poph org list")).toBeInTheDocument();
    });

    it("opens with Ctrl+K from anywhere outside a text field", async () => {
        build();
        expect(screen.queryByRole("dialog", { name: LABEL })).toBeNull();

        fireEvent.keyDown(window, { key: "k", ctrlKey: true });

        const field = await screen.findByRole("dialog", { name: LABEL });
        const input = within(field).getByRole("combobox");
        await waitFor(() => expect(input).toHaveFocus());
    });

    it("keeps Tab and Shift+Tab inside the dialog", async () => {
        const user = userEvent.setup();
        build();
        const field = await openByFocus();
        expect(field.contains(document.activeElement)).toBe(true);

        await user.tab();
        expect(field.contains(document.activeElement)).toBe(true);

        await user.tab({ shift: true });
        expect(field.contains(document.activeElement)).toBe(true);
    });

    it("groups results and keeps the palette input focused over the backdrop", async () => {
        build();
        const { field } = await openAndType("aurora");

        expect(within(field).getByRole("group", { name: "Organizations" })).toBeInTheDocument();
        expect(within(field).getByRole("option", { name: /Clinica Aurora/ })).toBeInTheDocument();
        expect(within(field).getByRole("combobox")).toHaveFocus();
    });
});
