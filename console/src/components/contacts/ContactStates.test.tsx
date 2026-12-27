import { act, render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { afterEach, describe, expect, it, vi } from "vitest";
import { contacts as enUSContacts } from "../../i18n/en-US/contacts";
import { contacts as ptBRContacts } from "../../i18n/pt-BR/contacts";
import { setLocale } from "../../i18n";
import {
    ContactChannelDisconnected,
    ContactDetailsSkeleton,
    ContactEmptyChannelState,
    ContactEmptyOrgState,
    ContactErrorState,
    ContactListLoading,
    ContactManyUnnamedState,
    ContactNoResultsState,
    ContactNotFoundState,
    ContactOfflineState,
    ContactSyncingState,
} from "./ContactStates";

afterEach(() => {
    vi.useRealTimers();
});

describe("ContactStates", () => {
    it("shows skeleton rows while the list loads", () => {
        const { container } = render(<ContactListLoading rows={4} />);
        const status = screen.getByRole("status");
        expect(status).toHaveAttribute("aria-busy", "true");
        expect(within(status).getByText(enUSContacts.loading)).toBeInTheDocument();
        expect(container.querySelectorAll(".poph-contact-states__skeleton-row")).toHaveLength(4);
    });

    it("shows the first sync message with growing list rows", () => {
        const { container } = render(<ContactSyncingState rows={3} />);
        expect(screen.getByText(enUSContacts.syncing)).toBeInTheDocument();
        expect(container.querySelectorAll(".poph-contact-states__skeleton-row")).toHaveLength(3);
    });

    it("shows the organization and channel empty states with their actions", async () => {
        const user = userEvent.setup();
        const onSync = vi.fn();
        const { rerender } = render(<ContactEmptyOrgState />);
        expect(screen.getByText(enUSContacts.emptyOrg)).toBeInTheDocument();

        rerender(<ContactEmptyChannelState onSync={onSync} />);
        expect(screen.getByText(enUSContacts.emptyChannel)).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: enUSContacts.syncNow }));
        expect(onSync).toHaveBeenCalledTimes(1);

        rerender(<ContactEmptyChannelState synced />);
        expect(screen.getByText(enUSContacts.emptySyncedChannel)).toBeVisible();
        expect(screen.queryByRole("button", { name: enUSContacts.syncNow })).toBeNull();
    });

    it("shows the searched term and clears it", async () => {
        const user = userEvent.setup();
        const onClear = vi.fn();
        render(<ContactNoResultsState query="Zoe" onClear={onClear} />);
        expect(screen.getByText("No contacts found for “Zoe”.")).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: enUSContacts.clearSearch }));
        expect(onClear).toHaveBeenCalledTimes(1);
    });

    it("shows the error state with a retry action", async () => {
        const user = userEvent.setup();
        const onRetry = vi.fn();
        render(<ContactErrorState onRetry={onRetry} />);
        expect(screen.getByRole("alert")).toHaveTextContent(enUSContacts.loadError);
        await user.click(screen.getByRole("button", { name: enUSContacts.retry }));
        expect(onRetry).toHaveBeenCalledTimes(1);
    });

    it("shows the not found state and offers a way back", async () => {
        const user = userEvent.setup();
        const onBack = vi.fn();
        render(<ContactNotFoundState onBack={onBack} />);
        expect(screen.getByText(enUSContacts.notFoundTitle)).toBeInTheDocument();
        expect(screen.getByText(enUSContacts.notFoundDescription)).toBeInTheDocument();
        await user.click(screen.getByRole("button", { name: enUSContacts.back }));
        expect(onBack).toHaveBeenCalledTimes(1);
    });

    it("shows the disconnected notice with the date and the reconnect action for whoever can", async () => {
        const user = userEvent.setup();
        const onReconnect = vi.fn();
        const { rerender } = render(
            <ContactChannelDisconnected date="24/11/2026 10:00" onReconnect={onReconnect} />,
        );
        expect(screen.getByRole("alert")).toHaveTextContent("Last updated: 24/11/2026 10:00.");
        await user.click(screen.getByRole("button", { name: enUSContacts.reconnect }));
        expect(onReconnect).toHaveBeenCalledTimes(1);

        rerender(<ContactChannelDisconnected date="24/11/2026 10:00" />);
        expect(screen.queryByRole("button", { name: enUSContacts.reconnect })).toBeNull();
    });

    it("shows the unnamed contacts hint with the hidden count", () => {
        render(<ContactManyUnnamedState hidden={12} />);
        expect(screen.getByText(enUSContacts.manyUnnamed)).toBeInTheDocument();
        expect(screen.getByText("12 hidden")).toBeInTheDocument();
    });

    it("shows the offline state with retry", async () => {
        const user = userEvent.setup();
        const onRetry = vi.fn();
        render(<ContactOfflineState onRetry={onRetry} />);
        expect(screen.getByRole("alert")).toHaveTextContent(enUSContacts.offline);
        await user.click(screen.getByRole("button", { name: enUSContacts.retry }));
        expect(onRetry).toHaveBeenCalledTimes(1);
    });

    it("shows the detail skeleton with the same top geometry", () => {
        const { container } = render(<ContactDetailsSkeleton />);
        const top = container.querySelector(".poph-contact-details__top--skeleton");
        expect(top).not.toBeNull();
        expect(top?.querySelector(".sofa-skeleton__line")).toBeInTheDocument();
        expect(container.querySelector("[data-testid='contact-details-skeleton']")).toBeInTheDocument();
    });

    it("renders in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        render(<ContactEmptyOrgState />);
        expect(screen.getByText(ptBRContacts.emptyOrg)).toBeInTheDocument();
    });

    it("keeps every key in both contact catalogues with the same placeholders", () => {
        expect(Object.keys(enUSContacts).sort()).toEqual(Object.keys(ptBRContacts).sort());
        for (const key of Object.keys(ptBRContacts) as Array<keyof typeof ptBRContacts>) {
            const placeholders = (value: string) => [...value.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();
            expect(enUSContacts[key].trim(), key).not.toBe("");
            expect(placeholders(enUSContacts[key]), key).toEqual(placeholders(ptBRContacts[key]));
        }
    });
});
