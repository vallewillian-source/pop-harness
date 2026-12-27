import { act, cleanup, fireEvent, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { buildContactIndex } from "../../contacts/contactIndex";
import { contacts as enUSContacts } from "../../i18n/en-US/contacts";
import { LetterIndex } from "./LetterIndex";

const METRICS = { rowHeight: 56, sectionHeight: 28 };

function indexOf(letters: { letter: string; count: number; offset: number }[]) {
    return buildContactIndex(letters, METRICS);
}

afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

describe("LetterIndex", () => {
    it("renders # before A to Z and dims letters without contacts", () => {
        const index = indexOf([
            { letter: "A", count: 3, offset: 0 },
            { letter: "M", count: 2, offset: 3 },
            { letter: "Z", count: 1, offset: 5 },
        ]);
        render(
            <LetterIndex
                sections={index.sections}
                currentLetter="A"
                onJump={vi.fn()}
            />,
        );
        const slider = screen.getByRole("slider", { name: enUSContacts.letterIndex });
        const letters = Array.from(slider.querySelectorAll("[data-letter]")).map(
            (node) => node.getAttribute("data-letter"),
        );
        expect(letters).toEqual("#ABCDEFGHIJKLMNOPQRSTUVWXYZ".split(""));
        expect(slider.querySelector("[data-letter='A']")).toHaveAttribute("data-present", "true");
        expect(slider.querySelector("[data-letter='M']")).toHaveAttribute("data-present", "true");
        expect(slider.querySelector("[data-letter='B']")).toHaveAttribute("data-present", "false");
        expect(slider.querySelector("[data-letter='#']")).toHaveAttribute("data-present", "false");
        expect(slider).toHaveAttribute("aria-valuetext", "A, 3 contacts");
        expect(slider).toHaveAttribute("tabindex", "0");
    });

    it("jumps on click, shows the 48px bubble and announces the letter and count", () => {
        const index = indexOf([
            { letter: "A", count: 3, offset: 0 },
            { letter: "M", count: 2, offset: 3 },
        ]);
        const onJump = vi.fn();
        render(
            <LetterIndex
                sections={index.sections}
                currentLetter="A"
                onJump={onJump}
            />,
        );
        const slider = screen.getByRole("slider");
        fireEvent.click(slider.querySelector("[data-letter='M']") as HTMLElement);
        expect(onJump).toHaveBeenLastCalledWith("M");
        expect(screen.getByTestId("contacts-letter-bubble")).toHaveTextContent("M");
        expect(screen.getByTestId("contacts-letter-announcement")).toHaveTextContent(
            "M, 2 contacts",
        );

        const calls = onJump.mock.calls.length;
        fireEvent.click(slider.querySelector("[data-letter='B']") as HTMLElement);
        expect(onJump.mock.calls.length).toBe(calls);
    });

    it("puts numbers and symbols first for pointer and keyboard navigation", () => {
        const index = indexOf([
            { letter: "A", count: 2, offset: 0 },
            { letter: "Z", count: 1, offset: 2 },
            { letter: "#", count: 2, offset: 3 },
        ]);
        const onJump = vi.fn();
        render(
            <LetterIndex
                sections={index.sections}
                currentLetter="A"
                onJump={onJump}
            />,
        );
        const slider = screen.getByRole("slider");
        const hash = slider.querySelector("[data-letter='#']") as HTMLElement;
        expect(hash).toHaveAttribute("data-present", "true");
        expect(hash).toBe(slider.querySelector("[data-letter]")?.parentElement?.firstElementChild);
        expect(slider).toHaveAttribute("aria-orientation", "vertical");
        expect(slider).toHaveAttribute("aria-valuenow", "1");
        fireEvent.keyDown(slider, { key: "Home" });
        expect(onJump).toHaveBeenLastCalledWith("#");
        fireEvent.keyDown(slider, { key: "ArrowDown" });
        expect(onJump).toHaveBeenLastCalledWith("A");
        fireEvent.keyDown(slider, { key: "End" });
        expect(onJump).toHaveBeenLastCalledWith("Z");
        fireEvent.click(hash);
        expect(onJump).toHaveBeenLastCalledWith("#");
        expect(screen.getByTestId("contacts-letter-announcement")).toHaveTextContent(
            "Numbers and symbols, 2 contacts",
        );
    });

    it("keeps the keyboard position when a short section cannot scroll to the top", () => {
        vi.useFakeTimers();
        const index = indexOf([
            { letter: "A", count: 1, offset: 0 },
            { letter: "B", count: 1, offset: 1 },
            { letter: "Z", count: 1, offset: 2 },
        ]);
        const onJump = vi.fn();
        render(<LetterIndex sections={index.sections} currentLetter="A" onJump={onJump} />);
        const slider = screen.getByRole("slider");
        slider.focus();
        fireEvent.keyDown(slider, { key: "End" });
        act(() => vi.advanceTimersByTime(700));
        expect(slider).toHaveAttribute("aria-valuetext", "Z, 1 contact");
        fireEvent.keyDown(slider, { key: "ArrowUp" });
        expect(onJump).toHaveBeenLastCalledWith("B");
    });

    it("announces one contact with the singular phrase", () => {
        const index = indexOf([{ letter: "Z", count: 1, offset: 0 }]);
        render(
            <LetterIndex
                sections={index.sections}
                currentLetter="Z"
                onJump={vi.fn()}
            />,
        );
        const slider = screen.getByRole("slider");
        expect(slider).toHaveAttribute("aria-valuetext", "Z, 1 contact");
        fireEvent.keyDown(slider, { key: "End" });
        expect(screen.getByTestId("contacts-letter-announcement")).toHaveTextContent(
            "Z, 1 contact",
        );
    });

    it("moves between letters with the arrow keys of the single focus stop", () => {
        const index = indexOf([
            { letter: "A", count: 3, offset: 0 },
            { letter: "M", count: 2, offset: 3 },
            { letter: "Z", count: 1, offset: 5 },
        ]);
        const onJump = vi.fn();
        const view = render(
            <LetterIndex
                sections={index.sections}
                currentLetter="A"
                onJump={onJump}
            />,
        );
        const slider = screen.getByRole("slider");
        slider.focus();
        fireEvent.keyDown(slider, { key: "ArrowDown" });
        expect(onJump).toHaveBeenLastCalledWith("M");
        view.rerender(
            <LetterIndex
                sections={index.sections}
                currentLetter="M"
                onJump={onJump}
            />,
        );
        fireEvent.keyDown(screen.getByRole("slider"), { key: "ArrowDown" });
        expect(onJump).toHaveBeenLastCalledWith("Z");
        view.rerender(
            <LetterIndex
                sections={index.sections}
                currentLetter="Z"
                onJump={onJump}
            />,
        );
        fireEvent.keyDown(screen.getByRole("slider"), { key: "ArrowUp" });
        expect(onJump).toHaveBeenLastCalledWith("M");
        fireEvent.keyDown(screen.getByRole("slider"), { key: "Home" });
        expect(onJump).toHaveBeenLastCalledWith("A");
        fireEvent.keyDown(screen.getByRole("slider"), { key: "End" });
        expect(onJump).toHaveBeenLastCalledWith("Z");
    });

    it("supports pointer drag across the index with the bubble tracking the letter", () => {
        class PointerEventPolyfill extends MouseEvent {
            readonly pointerId: number;

            constructor(type: string, params: PointerEventInit = {}) {
                super(type, params);
                this.pointerId = params.pointerId ?? 0;
            }
        }
        vi.stubGlobal("PointerEvent", PointerEventPolyfill);
        const index = indexOf([
            { letter: "A", count: 3, offset: 0 },
            { letter: "M", count: 2, offset: 3 },
            { letter: "Z", count: 1, offset: 5 },
        ]);
        const onJump = vi.fn();
        render(
            <LetterIndex
                sections={index.sections}
                currentLetter="A"
                onJump={onJump}
            />,
        );
        const slider = screen.getByRole("slider");
        slider.querySelectorAll("[data-letter]").forEach((slot, index) => {
            slot.getBoundingClientRect = () => new DOMRect(0, index * 16, 36, 16);
        });
        const letterY = (letter: string) => {
            const slot = "#ABCDEFGHIJKLMNOPQRSTUVWXYZ".indexOf(letter);
            return ((slot + 0.5) / 27) * 432;
        };
        fireEvent.pointerDown(slider, { clientY: letterY("A"), button: 0, pointerId: 1 });
        expect(screen.getByTestId("contacts-letter-bubble")).toHaveTextContent("A");
        fireEvent.pointerMove(slider, { clientY: letterY("M"), pointerId: 1 });
        expect(onJump).toHaveBeenLastCalledWith("M");
        expect(screen.getByTestId("contacts-letter-bubble")).toHaveTextContent("M");
        expect(screen.getByTestId("contacts-letter-announcement")).toHaveTextContent(
            "M, 2 contacts",
        );
        fireEvent.pointerMove(slider, { clientY: letterY("Z"), pointerId: 1 });
        expect(onJump).toHaveBeenLastCalledWith("Z");
        fireEvent.pointerUp(slider, { pointerId: 1 });
        expect(onJump).toHaveBeenLastCalledWith("Z");
    });
});
