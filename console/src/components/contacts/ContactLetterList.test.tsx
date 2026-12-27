import { createRef } from "react";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import type { ContactItem } from "../../api/contacts";
import { buildContactIndex } from "../../contacts/contactIndex";
import { formatContactPhone } from "../../contacts/contactFormat";
import { ContactLetterList, type ContactLetterListHandle } from "./ContactLetterList";

const METRICS = { rowHeight: 56, sectionHeight: 28 };
const ORG = "org_letter_list";

function contact(index: number, letter: string, name?: string): ContactItem {
    return {
        id: `ct_${String(index).padStart(5, "0")}`,
        name: name ?? `${letter} Contact ${String(index).padStart(5, "0")}`,
        letter,
        phone: `5511900${String(index).padStart(6, "0")}`,
        avatar_version: null,
        origins: [],
        last_contact_at: 1700000000000,
    };
}

function indexOf(letters: { letter: string; count: number; offset: number }[]) {
    return buildContactIndex(letters, METRICS);
}

function rowElements(): HTMLElement[] {
    return Array.from(document.querySelectorAll<HTMLElement>("[data-contact-row='true']"));
}

afterEach(() => {
    cleanup();
    vi.unstubAllGlobals();
});

describe("ContactLetterList", () => {
    it("renders only the visible rows with a 10-row buffer for 10 thousand contacts", () => {
        const items = Array.from({ length: 10000 }, (_, index) =>
            contact(index, "A", `Alpha ${String(index).padStart(5, "0")}`),
        );
        const index = indexOf([{ letter: "A", count: items.length, offset: 0 }]);
        const ensureRange = vi.fn();
        render(
            <ContactLetterList
                orgId={ORG}
                index={index}
                items={items}
                selectedId={null}
                onSelect={vi.fn()}
                onCurrentLetterChange={vi.fn()}
                ensureRange={ensureRange}
            />,
        );
        expect(rowElements().length).toBeGreaterThan(0);
        expect(rowElements().length).toBeLessThan(60);
        expect(screen.getByText("Alpha 00000")).toBeInTheDocument();
        expect(screen.queryByText("Alpha 05000")).toBeNull();

        const list = screen.getByTestId("contacts-list-scroll");
        fireEvent.scroll(list, { target: { scrollTop: 280000 } });
        expect(rowElements().length).toBeGreaterThan(0);
        expect(rowElements().length).toBeLessThan(60);
        expect(screen.getByText("Alpha 04999")).toBeInTheDocument();
        expect(
            ensureRange.mock.calls.some(
                ([start, end]) =>
                    typeof start === "number" && typeof end === "number" && start <= 4999 && end > 4999,
            ),
        ).toBe(true);
    });

    it("renders the phone formatted and selects a row on click", () => {
        const alice = contact(1, "A", "Alice Novak");
        const items = [alice];
        const index = indexOf([{ letter: "A", count: 1, offset: 0 }]);
        const onSelect = vi.fn();
        render(
            <ContactLetterList
                orgId={ORG}
                index={index}
                items={items}
                selectedId={null}
                onSelect={onSelect}
                onCurrentLetterChange={vi.fn()}
                ensureRange={vi.fn()}
            />,
        );
        const row = rowElements()[0] as HTMLElement;
        expect(row).toHaveTextContent("Alice Novak");
        expect(row).toHaveTextContent(formatContactPhone(alice.phone));
        fireEvent.click(row);
        expect(onSelect).toHaveBeenCalledWith(alice);
    });

    it("keeps the current letter stuck at the top and pushes it away with the next", () => {
        const items = [
            ...Array.from({ length: 5 }, (_, index) => contact(index, "A")),
            ...Array.from({ length: 5 }, (_, index) => contact(5 + index, "B")),
        ];
        const index = indexOf([
            { letter: "A", count: 5, offset: 0 },
            { letter: "B", count: 5, offset: 5 },
        ]);
        render(
            <ContactLetterList
                orgId={ORG}
                index={index}
                items={items}
                selectedId={null}
                onSelect={vi.fn()}
                onCurrentLetterChange={vi.fn()}
                ensureRange={vi.fn()}
            />,
        );
        const list = screen.getByTestId("contacts-list-scroll");
        const sticky = () => screen.getByTestId("contacts-sticky-letter");

        expect(sticky()).toHaveAttribute("data-letter", "A");
        expect(sticky().style.transform).toBe("translateY(0px)");

        fireEvent.scroll(list, { target: { scrollTop: 298 } });
        expect(sticky()).toHaveAttribute("data-letter", "A");
        expect(sticky().style.transform).toBe("translateY(-18px)");

        fireEvent.scroll(list, { target: { scrollTop: 308 } });
        expect(sticky()).toHaveAttribute("data-letter", "B");
        expect(sticky().style.transform).toBe("translateY(0px)");
    });

    it("jumps to a letter through the imperative handle and tracks the current letter", () => {
        const items = [
            ...Array.from({ length: 10 }, (_, index) => contact(index, "A")),
            ...Array.from({ length: 5 }, (_, index) => contact(10 + index, "M")),
            ...Array.from({ length: 10 }, (_, index) => contact(15 + index, "Z")),
        ];
        const index = indexOf([
            { letter: "A", count: 10, offset: 0 },
            { letter: "M", count: 5, offset: 10 },
            { letter: "Z", count: 10, offset: 15 },
        ]);
        const ref = createRef<ContactLetterListHandle>();
        const onCurrentLetterChange = vi.fn();
        render(
            <ContactLetterList
                ref={ref}
                orgId={ORG}
                index={index}
                items={items}
                selectedId={null}
                onSelect={vi.fn()}
                onCurrentLetterChange={onCurrentLetterChange}
                ensureRange={vi.fn()}
            />,
        );
        const list = screen.getByTestId("contacts-list-scroll");
        act(() => {
            ref.current?.jumpToLetter("M");
        });
        expect(list.scrollTop).toBe(28 + 10 * 56);
        expect(screen.getByTestId("contacts-sticky-letter")).toHaveAttribute("data-letter", "M");
        expect(onCurrentLetterChange).toHaveBeenCalledWith("A");
        expect(onCurrentLetterChange).toHaveBeenLastCalledWith("M");
    });

    it("moves the active row with the arrows and opens it with Enter", () => {
        const items = [
            contact(0, "A", "Alice Novak"),
            contact(1, "B", "Bruno Meyer"),
            contact(2, "C", "Carla Ortiz"),
        ];
        const index = indexOf([
            { letter: "A", count: 1, offset: 0 },
            { letter: "B", count: 1, offset: 1 },
            { letter: "C", count: 1, offset: 2 },
        ]);
        const onSelect = vi.fn();
        render(
            <ContactLetterList
                orgId={ORG}
                index={index}
                items={items}
                selectedId={null}
                onSelect={onSelect}
                onCurrentLetterChange={vi.fn()}
                ensureRange={vi.fn()}
            />,
        );
        const list = screen.getByRole("listbox");
        list.focus();
        fireEvent.keyDown(list, { key: "ArrowDown" });
        const firstId = list.getAttribute("aria-activedescendant");
        expect(document.getElementById(firstId ?? "")).toHaveTextContent("Alice Novak");
        fireEvent.keyDown(list, { key: "ArrowDown" });
        const secondId = list.getAttribute("aria-activedescendant");
        expect(document.getElementById(secondId ?? "")).toHaveTextContent("Bruno Meyer");
        expect(document.getElementById(secondId ?? "")).toHaveClass(
            "poph-contacts-modal__row--active",
        );
        fireEvent.keyDown(list, { key: "Enter" });
        expect(onSelect).toHaveBeenCalledWith(items[1]);

        fireEvent.pointerDown(document.getElementById(secondId ?? "") as HTMLElement);
        expect(list).toHaveAttribute("data-pointer-selection", "true");
        fireEvent.keyDown(list, { key: "ArrowUp" });
        expect(list).toHaveAttribute("data-pointer-selection", "false");
        fireEvent.keyDown(list, { key: "ArrowUp" });
        fireEvent.keyDown(list, { key: "Enter" });
        expect(onSelect).toHaveBeenLastCalledWith(items[0]);
    });

    it("marks the selected row as selected", () => {
        const items = [contact(0, "A", "Alice Novak"), contact(1, "B", "Bruno Meyer")];
        const index = indexOf([
            { letter: "A", count: 1, offset: 0 },
            { letter: "B", count: 1, offset: 1 },
        ]);
        render(
            <ContactLetterList
                orgId={ORG}
                index={index}
                items={items}
                selectedId="ct_00001"
                onSelect={vi.fn()}
                onCurrentLetterChange={vi.fn()}
                ensureRange={vi.fn()}
            />,
        );
        const row = document.querySelector("[data-contact-id='ct_00001']");
        expect(row).toHaveAttribute("aria-selected", "true");
        expect(row).toHaveClass("poph-contacts-modal__row--selected");
        expect(
            screen
                .getAllByRole("option")
                .find((option) => option.getAttribute("data-contact-id") === "ct_00000"),
        ).toHaveAttribute("aria-selected", "false");
    });

    it("waits for an unloaded row before opening it with Enter", async () => {
        const items: (ContactItem | null)[] = [null, contact(1, "B", "Bruno Meyer")];
        const index = indexOf([
            { letter: "A", count: 1, offset: 0 },
            { letter: "B", count: 1, offset: 1 },
        ]);
        const ensureRange = vi.fn();
        const onSelect = vi.fn();
        const view = render(
            <ContactLetterList
                orgId={ORG}
                index={index}
                items={items}
                selectedId={null}
                onSelect={onSelect}
                onCurrentLetterChange={vi.fn()}
                ensureRange={ensureRange}
            />,
        );
        const list = screen.getByRole("listbox");
        list.focus();
        fireEvent.keyDown(list, { key: "ArrowDown" });
        fireEvent.keyDown(list, { key: "Enter" });
        expect(onSelect).not.toHaveBeenCalled();
        expect(ensureRange).toHaveBeenCalledWith(0, 1);

        const loaded = [contact(0, "A", "Alice Novak"), contact(1, "B", "Bruno Meyer")];
        view.rerender(
            <ContactLetterList
                orgId={ORG}
                index={index}
                items={loaded}
                selectedId={null}
                onSelect={onSelect}
                onCurrentLetterChange={vi.fn()}
                ensureRange={ensureRange}
            />,
        );
        await waitFor(() => expect(onSelect).toHaveBeenCalledWith(loaded[0]));
    });
});
