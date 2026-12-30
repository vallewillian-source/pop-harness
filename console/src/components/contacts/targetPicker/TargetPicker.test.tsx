import { useState } from "react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { SofaModal } from "@sofacoding/sofa-ui";
import { TargetPicker } from "./TargetPicker";
import type {
    TargetPickerChoice,
    TargetPickerLabels,
    TargetPickerProps,
    TargetPickerSection,
} from "./types";

const labels: TargetPickerLabels = {
    placeholder: "Search colleague, contact or number",
    useNewNumber: "Use a new number",
    useNewNumberHint: "Type the number with area code",
    usePhone: (phone) => `Use ${phone}`,
    phoneQueryHint: "Open as a new number",
    resultsCount: (count) => (count === 1 ? "1 result" : `${count} results`),
    loading: "Searching contacts…",
    loadMore: "Load more",
    emptyTitle: "No contacts found",
    emptyBody: "Check the name or type a number with area code to start a new conversation.",
    emptyAction: "Use a new number",
    errorTitle: "We couldn't load the contacts",
    errorBody: "Check your connection and try again.",
    errorRetry: "Try again",
};

const sections: readonly TargetPickerSection[] = [
    {
        id: "team",
        label: "Team",
        options: [
            { id: "alice", label: "Alice Baker", description: "Operator · Commercial", avatarTone: "member" },
        ],
    },
    {
        id: "org",
        label: "Company contacts",
        options: [
            { id: "carla", label: "Carla Miles", description: "+55 11 98765-4321" },
        ],
    },
    {
        id: "whatsapp",
        label: "WhatsApp",
        options: [
            { id: "diana", label: "Diana Foster", description: "+55 11 91234-5678" },
        ],
    },
];

type SelectSpy = ReturnType<typeof vi.fn<(choice: TargetPickerChoice) => void>>;

function renderPicker(props: Partial<TargetPickerProps> = {}) {
    const fallback = vi.fn<(choice: TargetPickerChoice) => void>();
    const onSelect = (props.onSelect ?? fallback) as SelectSpy;
    const utils = render(
        <TargetPicker
            label="With whom"
            sections={sections}
            labels={labels}
            onSelect={onSelect}
            {...props}
        />,
    );
    return { onSelect, ...utils };
}

function combobox(): HTMLElement {
    return screen.getByRole("combobox", { name: "With whom" });
}

function selectedOptionText(): string {
    const activeId = combobox().getAttribute("aria-activedescendant");
    return activeId === null
        ? ""
        : (document.getElementById(activeId)?.textContent ?? "");
}

afterEach(() => {
    vi.restoreAllMocks();
});

describe("TargetPicker", () => {
    it("opens the listbox on focus and exposes the ARIA combobox contract", async () => {
        const user = userEvent.setup();
        renderPicker();
        const input = combobox();
        expect(input).toHaveAttribute("aria-expanded", "false");
        expect(input).toHaveAttribute("aria-haspopup", "listbox");
        expect(input).toHaveAttribute("aria-autocomplete", "list");
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();

        await user.click(input);

        expect(input).toHaveAttribute("aria-expanded", "true");
        const listbox = screen.getByRole("listbox", { name: "With whom" });
        expect(input).toHaveAttribute("aria-controls", listbox.id);
        expect(screen.getAllByRole("group").map((group) => group.getAttribute("aria-labelledby"))).not.toContain(null);
        expect(screen.getByRole("group", { name: "Team" })).toBeInTheDocument();
        expect(screen.getByRole("group", { name: "Company contacts" })).toBeInTheDocument();
        expect(screen.getByRole("group", { name: "WhatsApp" })).toBeInTheDocument();
        expect(screen.getAllByRole("option")).toHaveLength(4);
        expect(screen.getByRole("status")).toHaveTextContent("3 results");
        expect(selectedOptionText()).toContain("Alice Baker");
        expect(input).toHaveAttribute("aria-activedescendant");
    });

    it("moves the active option with arrows, Home and End and selects with Enter", () => {
        const { onSelect } = renderPicker({ defaultOpen: true });
        const input = combobox();
        expect(input).toHaveAttribute("aria-expanded", "true");
        expect(selectedOptionText()).toContain("Alice Baker");

        fireEvent.keyDown(input, { key: "ArrowDown" });
        expect(selectedOptionText()).toContain("Carla Miles");
        fireEvent.keyDown(input, { key: "ArrowDown" });
        expect(selectedOptionText()).toContain("Diana Foster");
        fireEvent.keyDown(input, { key: "ArrowUp" });
        expect(selectedOptionText()).toContain("Carla Miles");
        fireEvent.keyDown(input, { key: "End" });
        expect(selectedOptionText()).toContain("Use a new number");
        fireEvent.keyDown(input, { key: "Home" });
        expect(selectedOptionText()).toContain("Alice Baker");

        fireEvent.keyDown(input, { key: "ArrowDown" });
        fireEvent.keyDown(input, { key: "Enter" });

        expect(onSelect).toHaveBeenCalledTimes(1);
        expect(onSelect).toHaveBeenCalledWith({
            kind: "option",
            option: sections[1]?.options[0],
            sectionId: "org",
        });
        expect(input).toHaveAttribute("aria-expanded", "false");
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    });

    it("selects an option with pointer click and updates the active row on hover", async () => {
        const user = userEvent.setup();
        const { onSelect } = renderPicker({ defaultOpen: true });
        const diana = screen.getByRole("option", { name: /Diana Foster/ });
        fireEvent.mouseEnter(diana);
        expect(selectedOptionText()).toContain("Diana Foster");
        await user.click(diana);
        expect(onSelect).toHaveBeenCalledTimes(1);
        expect(onSelect).toHaveBeenCalledWith({
            kind: "option",
            option: sections[2]?.options[0],
            sectionId: "whatsapp",
        });
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    });

    it("selects the new number action with Enter and closes the listbox", () => {
        const { onSelect } = renderPicker({ defaultOpen: true });
        const input = combobox();
        fireEvent.keyDown(input, { key: "End" });
        fireEvent.keyDown(input, { key: "Enter" });
        expect(onSelect).toHaveBeenCalledWith({ kind: "new-number" });
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    });

    it("opens an empty listbox with ArrowDown and opens on ArrowUp at the last entry", () => {
        renderPicker();
        const input = combobox();
        fireEvent.keyDown(input, { key: "ArrowDown" });
        expect(screen.getByRole("listbox")).toBeInTheDocument();
        expect(selectedOptionText()).toContain("Alice Baker");
        fireEvent.keyDown(input, { key: "Escape" });
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
        fireEvent.keyDown(input, { key: "ArrowUp" });
        expect(selectedOptionText()).toContain("Use a new number");
    });

    it("filters locally by name and by phone digits without network calls", () => {
        const fetchSpy = vi.spyOn(globalThis, "fetch");
        const { onSelect } = renderPicker({ defaultOpen: true });
        const input = combobox();

        fireEvent.change(input, { target: { value: "diana" } });
        expect(screen.queryByRole("option", { name: /Alice Baker/ })).not.toBeInTheDocument();
        expect(screen.getByRole("option", { name: /Diana Foster/ })).toBeInTheDocument();
        expect(screen.getByRole("status")).toHaveTextContent("1 result");

        fireEvent.change(input, { target: { value: "98765" } });
        expect(screen.getByRole("option", { name: /Carla Miles/ })).toBeInTheDocument();
        expect(screen.queryByRole("option", { name: /Diana Foster/ })).not.toBeInTheDocument();

        fireEvent.change(input, { target: { value: "zzz" } });
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
        expect(screen.getByText("No contacts found")).toBeInTheDocument();
        expect(screen.getByRole("status")).toHaveTextContent("0 results");
        fireEvent.click(screen.getByRole("button", { name: "Use a new number" }));
        expect(onSelect).toHaveBeenCalledWith({ kind: "new-number" });
        expect(fetchSpy).not.toHaveBeenCalled();
    });

    it("offers a formatted phone suggestion for a complete phone-like query", () => {
        const { onSelect } = renderPicker({ defaultOpen: true, defaultQuery: "11 91234-5678" });
        const option = screen.getByRole("option", {
            name: /Use \+55 \(11\) 91234-5678/,
        });
        expect(option).toHaveTextContent("Open as a new number");
        expect(screen.getAllByRole("option")).toHaveLength(1);
        expect(screen.getByRole("status")).toHaveTextContent("1 result");
        expect(screen.queryByRole("group")).not.toBeInTheDocument();
        expect(selectedOptionText()).toContain("Use +55 (11) 91234-5678");

        fireEvent.keyDown(combobox(), { key: "Enter" });
        expect(onSelect).toHaveBeenCalledTimes(1);
        const choice = onSelect.mock.calls[0]?.[0] as TargetPickerChoice | undefined;
        expect(choice?.kind).toBe("phone");
        if (choice?.kind === "phone") {
            expect(choice.phone.e164).toBe("+5511912345678");
            expect(choice.phone.display).toBe("+55 (11) 91234-5678");
            expect(choice.phone.country.iso2).toBe("BR");
        }
    });

    it("does not offer a phone suggestion for incomplete or letter-bearing queries", () => {
        renderPicker({ defaultOpen: true, defaultQuery: "11 9000" });
        expect(screen.queryByRole("option", { name: /Use \+55/ })).not.toBeInTheDocument();
        expect(screen.getByText("No contacts found")).toBeInTheDocument();

        fireEvent.change(combobox(), { target: { value: "call 11912345678" } });
        expect(screen.queryByRole("option", { name: /Use \+55/ })).not.toBeInTheDocument();
        expect(screen.getByText("No contacts found")).toBeInTheDocument();
    });

    it("supports a controlled query", async () => {
        const user = userEvent.setup();
        const onQueryChange = vi.fn();
        function Controlled() {
            const [query, setQuery] = useState("");
            return (
                <TargetPicker
                    label="With whom"
                    sections={sections}
                    labels={labels}
                    query={query}
                    onQueryChange={(next) => {
                        setQuery(next);
                        onQueryChange(next);
                    }}
                    onSelect={vi.fn()}
                    defaultOpen
                />
            );
        }
        render(<Controlled />);
        const input = combobox();
        await user.type(input, "carla");
        expect(onQueryChange).toHaveBeenLastCalledWith("carla");
        expect(input).toHaveValue("carla");
        expect(screen.getByRole("option", { name: /Carla Miles/ })).toBeInTheDocument();
        expect(screen.queryByRole("option", { name: /Alice Baker/ })).not.toBeInTheDocument();
    });

    it("renders the loading state with skeleton rows and a polite status", () => {
        const { container } = renderPicker({ defaultOpen: true, status: "loading" });
        const status = screen.getByRole("status");
        expect(status).toHaveTextContent("Searching contacts…");
        expect(status).toHaveAttribute("aria-live", "polite");
        expect(screen.queryByRole("option")).not.toBeInTheDocument();
        expect(container.querySelectorAll(".poph-target-picker__skeleton-row")).toHaveLength(3);
    });

    it("renders the error state with an alert and a retry action", () => {
        const onRetry = vi.fn();
        renderPicker({ defaultOpen: true, status: "error", onRetry });
        const alert = screen.getByRole("alert");
        expect(alert).toHaveTextContent("We couldn't load the contacts");
        expect(alert).toHaveTextContent("Check your connection and try again.");
        expect(screen.queryByRole("option")).not.toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: "Try again" }));
        expect(onRetry).toHaveBeenCalledTimes(1);
    });

    it("renders the empty state with the new number action", () => {
        const { onSelect } = renderPicker({ defaultOpen: true, sections: [] });
        expect(screen.getByText("No contacts found")).toBeInTheDocument();
        expect(screen.getByRole("status")).toHaveTextContent("0 results");
        fireEvent.click(screen.getByRole("button", { name: "Use a new number" }));
        expect(onSelect).toHaveBeenCalledWith({ kind: "new-number" });
    });

    it("shows the load more action and locks it while loading", () => {
        const onLoadMore = vi.fn();
        const { rerender } = renderPicker({ defaultOpen: true, hasMore: true, onLoadMore });
        const button = screen.getByRole("button", { name: "Load more" });
        fireEvent.click(button);
        expect(onLoadMore).toHaveBeenCalledTimes(1);

        rerender(
            <TargetPicker
                label="With whom"
                sections={sections}
                labels={labels}
                onSelect={vi.fn()}
                defaultOpen
                hasMore
                loadingMore
                onLoadMore={onLoadMore}
            />,
        );
        expect(screen.getByRole("button", { name: "Load more" })).toBeDisabled();
    });

    it("renders a selected option with aria-selected and the check marker", () => {
        const selectedSections: readonly TargetPickerSection[] = [
            {
                id: "team",
                label: "Team",
                options: [
                    { id: "alice", label: "Alice Baker", description: "Operator", selected: true },
                ],
            },
        ];
        renderPicker({ defaultOpen: true, sections: selectedSections });
        const option = screen.getByRole("option", { name: /Alice Baker/ });
        expect(option).toHaveAttribute("aria-selected", "true");
        expect(option.querySelector(".poph-target-picker__option-trailing svg")).not.toBeNull();
    });

    it("renders a disabled field with the visible reason and never opens", async () => {
        const user = userEvent.setup();
        renderPicker({ disabled: true, disabledReason: "No permission to search" });
        const input = combobox();
        expect(input).toBeDisabled();
        expect(input).toHaveAccessibleDescription("No permission to search");
        await user.click(input);
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    });

    it("closes the listbox on Tab and moves focus on", async () => {
        const user = userEvent.setup();
        render(
            <>
                <TargetPicker
                    label="With whom"
                    sections={sections}
                    labels={labels}
                    onSelect={vi.fn()}
                    defaultOpen
                />
                <button type="button">After</button>
            </>,
        );
        const input = combobox();
        input.focus();
        expect(screen.getByRole("listbox")).toBeInTheDocument();
        await user.tab();
        expect(screen.getByRole("button", { name: "After" })).toHaveFocus();
        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
    });

    it("handles 500 options without freezing and keeps keyboard navigation correct", () => {
        const many: readonly TargetPickerSection[] = [
            {
                id: "all",
                label: "Company contacts",
                options: Array.from({ length: 500 }, (_, index) => ({
                    id: `opt-${index}`,
                    label: `Contact ${String(index).padStart(3, "0")}`,
                    description: `+55 11 9${String(index).padStart(4, "0")}-0000`,
                })),
            },
        ];
        const onSelect = vi.fn();
        const startedAt = performance.now();
        renderPicker({ defaultOpen: true, sections: many, onSelect });
        const input = combobox();
        expect(screen.getAllByRole("option")).toHaveLength(501);
        expect(screen.getByRole("status")).toHaveTextContent("500 results");

        fireEvent.keyDown(input, { key: "End" });
        expect(selectedOptionText()).toContain("Use a new number");
        fireEvent.keyDown(input, { key: "ArrowUp" });
        expect(selectedOptionText()).toContain("Contact 499");
        fireEvent.keyDown(input, { key: "Home" });
        expect(selectedOptionText()).toContain("Contact 000");
        fireEvent.keyDown(input, { key: "End" });
        fireEvent.keyDown(input, { key: "ArrowUp" });
        fireEvent.keyDown(input, { key: "Enter" });

        const elapsed = performance.now() - startedAt;
        expect(elapsed).toBeLessThan(3000);
        expect(onSelect).toHaveBeenCalledWith({
            kind: "option",
            option: many[0]?.options[499],
            sectionId: "all",
        });

        fireEvent.change(input, { target: { value: "Contact 499" } });
        expect(screen.getByRole("option", { name: /Contact 499/ })).toBeInTheDocument();
        expect(screen.getAllByRole("option")).toHaveLength(2);
    });

    it("closes the listbox on Escape before closing the surrounding modal", async () => {
        const user = userEvent.setup();
        function ModalHarness() {
            const [open, setOpen] = useState(true);
            return (
                <>
                    <button type="button">Opener</button>
                    <SofaModal
                        open={open}
                        onOpenChange={setOpen}
                        title="Test modal"
                        closeLabel="Close"
                    >
                        <TargetPicker
                            label="With whom"
                            sections={sections}
                            labels={labels}
                            onSelect={vi.fn()}
                            defaultOpen
                        />
                    </SofaModal>
                </>
            );
        }
        render(<ModalHarness />);
        await waitFor(() => expect(screen.getByRole("button", { name: "Close" })).toHaveFocus());
        const input = await screen.findByRole("combobox", { name: "With whom" });
        await user.click(input);
        expect(screen.getByRole("listbox")).toBeInTheDocument();
        expect(screen.getByRole("dialog", { name: "Test modal" })).toBeInTheDocument();

        await user.keyboard("{Escape}");

        expect(screen.queryByRole("listbox")).not.toBeInTheDocument();
        expect(screen.getByRole("dialog", { name: "Test modal" })).toBeInTheDocument();
        expect(input).toHaveFocus();

        await user.keyboard("{Escape}");

        await waitFor(() => {
            expect(screen.queryByRole("dialog", { name: "Test modal" })).not.toBeInTheDocument();
        });
    });
});
