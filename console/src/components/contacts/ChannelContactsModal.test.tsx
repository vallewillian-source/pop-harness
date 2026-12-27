import { cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import { MemoryRouter } from "react-router-dom";
import { afterEach, describe, expect, it, vi } from "vitest";
import type {
    ContactDetail,
    ContactItem,
    ContactSource,
    ContactSyncState,
} from "../../api/contacts";
import { formatContactDateTime, formatContactPhone } from "../../contacts/contactFormat";
import type { ContactChangeEventLike } from "../../contacts/useContactList";
import { setLocale } from "../../i18n";
import { contacts as enUSContacts } from "../../i18n/en-US/contacts";
import { contacts as ptBRContacts } from "../../i18n/pt-BR/contacts";
import { apiError, FakeServer, type Call } from "../../testing/server";
import { waitForModalFocus } from "../../testing/modal";
import { ChannelContactsModal, type ChannelContactsModalProps } from "./ChannelContactsModal";

const ORG = "org_contacts_modal";
const INTEGRATION = "int_store";
const NOW = Date.UTC(2026, 11, 20, 15, 30, 0);

const SOURCE: ContactSource = {
    integration_id: INTEGRATION,
    label: "Fictional Store",
    kind: "whatsapp",
    personal: false,
    status: "active",
    connection_state: "connected",
};

function contact(index: number, letter: string, name?: string): ContactItem {
    return {
        id: `ct_${String(index).padStart(5, "0")}`,
        name: name ?? `${letter} Contact ${String(index).padStart(5, "0")}`,
        letter,
        phone: `5511900${String(index).padStart(6, "0")}`,
        avatar_version: null,
        origins: [{ integration_id: INTEGRATION, label: SOURCE.label, kind: "whatsapp" }],
        last_contact_at: NOW - index * 1000,
    };
}

const LETTER_ORDER = "ABCDEFGHIJKLMNOPQRSTUVWXYZ#".split("");

function lettersFor(items: readonly ContactItem[]) {
    const counts = new Map<string, number>();
    for (const item of items) counts.set(item.letter, (counts.get(item.letter) ?? 0) + 1);
    const letters: { letter: string; count: number; offset: number }[] = [];
    let offset = 0;
    for (const letter of LETTER_ORDER) {
        const count = counts.get(letter) ?? 0;
        if (count > 0) {
            letters.push({ letter, count, offset });
            offset += count;
        }
    }
    return letters;
}

function normalize(value: string): string {
    return value
        .normalize("NFD")
        .replace(/[\u0300-\u036f]/g, "")
        .toLowerCase();
}

function deferred<T>() {
    let resolve!: (value: T) => void;
    const promise = new Promise<T>((res) => {
        resolve = res;
    });
    return { promise, resolve };
}

function gateFirstContactsRequest(): { release: () => void } {
    const baseFetch = globalThis.fetch;
    const gate = deferred<void>();
    let gated = false;
    vi.stubGlobal(
        "fetch",
        vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
            const url =
                typeof input === "string"
                    ? input
                    : input instanceof URL
                      ? input.toString()
                      : input.url;
            if (!gated && url.includes("/contacts?")) {
                gated = true;
                await gate.promise;
            }
            return baseFetch(input, init);
        }),
    );
    return { release: () => gate.resolve() };
}

function detailFor(item: ContactItem): ContactDetail {
    return {
        id: item.id,
        name: item.name,
        letter: item.letter,
        phone: item.phone ?? null,
        avatar_version: item.avatar_version ?? null,
        integration_id: INTEGRATION,
        origins: [
            {
                integration_id: INTEGRATION,
                label: SOURCE.label,
                kind: "whatsapp",
                name: item.name,
                first_contact_at: NOW - 100000,
                last_contact_at: NOW - 1000,
            },
        ],
        first_contact_at: NOW - 100000,
        last_contact_at: NOW - 1000,
        updated_at: NOW,
        details: { version: 1, about: `About ${item.id}`, business: {} },
        details_at: NOW,
        conversations: [],
    };
}

type ServeOptions = {
    items: ContactItem[];
    sync?: ContactSyncState | null | ((filtered: ContactItem[]) => ContactSyncState | null);
    failList?: (call: Call, count: number) => { status: number; body?: unknown } | null;
};

function defaultSync(items: readonly ContactItem[]): ContactSyncState {
    return {
        state: "ok",
        last_completed_at: NOW,
        total: items.length,
        hidden: 0,
        error_code: null,
    };
}

function serve(options: ServeOptions): FakeServer {
    const server = new FakeServer();
    let listCount = 0;
    server.respond("POST", `/admin/v1/orgs/${ORG}/contacts/sync`, {
        status: 202,
        body: { requested: true },
    });
    server.respond("POST", `/refresh`, (call) => {
        const path = new URL(call.url, "http://test").pathname;
        const id = decodeURIComponent(path.split("/").slice(-2)[0] ?? "");
        const item = options.items.find((candidate) => candidate.id === id);
        if (item === undefined) return apiError(404, "not_found", "not found");
        return { status: 200, body: detailFor(item) };
    });
    server.respond("GET", `/admin/v1/orgs/${ORG}/contacts?`, (call) => {
        listCount += 1;
        const failure = options.failList?.(call, listCount) ?? null;
        if (failure !== null) return failure;
        const query = new URL(call.url, "http://test").searchParams;
        const term = (query.get("q") ?? "").trim();
        const offset = Number(query.get("offset") ?? 0);
        const limit = Number(query.get("limit") ?? 100);
        let matching = [...options.items];
        if (term !== "") {
            const needle = normalize(term);
            matching = matching.filter(
                (item) =>
                    normalize(item.name).includes(needle) ||
                    normalize(item.phone ?? "").includes(needle),
            );
        }
        const sync =
            typeof options.sync === "function"
                ? options.sync(matching)
                : options.sync === undefined
                  ? defaultSync(matching)
                  : options.sync;
        return {
            status: 200,
            body: {
                items: matching.slice(offset, offset + limit),
                total: matching.length,
                letters: lettersFor(matching),
                sync,
            },
        };
    });
    server.respond("GET", `/admin/v1/orgs/${ORG}/contacts/`, (call) => {
        const path = new URL(call.url, "http://test").pathname;
        if (path.endsWith("/channels")) return { status: 200, body: { items: [] } };
        const id = decodeURIComponent(path.split("/").pop() ?? "");
        const item = options.items.find((candidate) => candidate.id === id);
        if (item === undefined) return apiError(404, "not_found", "not found");
        return { status: 200, body: detailFor(item) };
    });
    return server.install();
}

type HostProps = Omit<
    ChannelContactsModalProps,
    "open" | "onOpenChange" | "orgId" | "source" | "canWrite"
> & {
    initialOpen?: boolean;
    source?: ContactSource;
    canWrite?: boolean;
};

function Host({
    initialOpen = true,
    source = SOURCE,
    canWrite = true,
    events = [],
    ...props
}: HostProps) {
    const [open, setOpen] = useState(initialOpen);
    return (
        <>
            <button type="button" onClick={() => setOpen(true)}>
                Open contacts modal
            </button>
            <output data-testid="open-state">{open ? "open" : "closed"}</output>
            <ChannelContactsModal
                open={open}
                onOpenChange={setOpen}
                orgId={ORG}
                source={source}
                canWrite={canWrite}
                events={events}
                {...props}
            />
        </>
    );
}

function renderModal(props: HostProps = {}) {
    return render(
        <MemoryRouter initialEntries={[`/orgs/${ORG}/channels`]}>
            <Host {...props} />
        </MemoryRouter>,
    );
}

async function openDialog(): Promise<HTMLElement> {
    const dialog = await screen.findByRole("dialog", { name: "Contacts · Fictional Store" });
    await waitForModalFocus();
    return dialog;
}

function rowElements(): HTMLElement[] {
    return Array.from(document.querySelectorAll<HTMLElement>("[data-contact-row='true']"));
}

afterEach(() => {
    cleanup();
    vi.useRealTimers();
    vi.unstubAllGlobals();
});

describe("ChannelContactsModal", () => {
    it("loads the channel contacts and shows the invitation until one is selected", async () => {
        const alice = contact(1, "A", "Alice Novak");
        const bruno = contact(2, "B", "Bruno Meyer");
        const server = serve({ items: [alice, bruno] });
        renderModal();
        const dialog = await openDialog();

        expect(await within(dialog).findByTestId("contacts-invite")).toHaveTextContent(
            enUSContacts.selectContact,
        );
        await waitFor(() => expect(rowElements().length).toBe(2));
        const rows = rowElements();
        expect(within(dialog).getByText("2 contacts")).toBeVisible();
        expect(within(dialog).getByText("WhatsApp")).toBeVisible();
        expect(rows[0]).toHaveTextContent("Alice Novak");
        expect(rows[0]).toHaveTextContent(formatContactPhone(alice.phone));
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)).toHaveLength(1);
        const listCall = server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)[0];
        expect(listCall?.url).toContain(`integration_id=${INTEGRATION}`);
        expect(listCall?.url).toContain("limit=100");

        fireEvent.click(rows[0] as HTMLElement);
        expect(await screen.findByText("About ct_00001")).toBeInTheDocument();
        expect(screen.getByRole("option", { name: /Alice Novak/ })).toHaveAttribute(
            "aria-selected",
            "true",
        );
    });

    it("keeps the selected contact and selection when a contacts.changed event arrives", async () => {
        const alice = contact(1, "A", "Alice Novak");
        const bruno = contact(2, "B", "Bruno Meyer");
        const server = serve({ items: [alice, bruno] });
        const events: ContactChangeEventLike[] = [];
        const { rerender } = renderModal({ events });
        await openDialog();
        await waitFor(() => expect(rowElements().length).toBe(2));

        fireEvent.click(document.querySelector("[data-contact-id='ct_00001']") as HTMLElement);
        expect(await screen.findByText("About ct_00001")).toBeInTheDocument();

        const before = server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`).length;
        rerender(
            <MemoryRouter initialEntries={[`/orgs/${ORG}/channels`]}>
                <Host
                    events={[
                        {
                            id: 1,
                            kind: "contacts.changed",
                            data: { scope: "channel", integration_id: INTEGRATION },
                        },
                    ]}
                />
            </MemoryRouter>,
        );
        await waitFor(() =>
            expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`).length).toBe(
                before + 1,
            ),
        );
        expect(screen.getByText("About ct_00001")).toBeInTheDocument();
        expect(screen.queryByTestId("contacts-invite")).toBeNull();
        expect(
            document.querySelector("[data-contact-id='ct_00001']"),
        ).toHaveAttribute("aria-selected", "true");
    });

    it("renders fewer than 60 contact rows in the DOM for 10 thousand contacts", async () => {
        const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZ".split("");
        const items = Array.from({ length: 10000 }, (_, index) => {
            const letter = alphabet[index % alphabet.length] ?? "A";
            return contact(index, letter);
        });
        serve({ items });
        renderModal();
        await openDialog();
        await waitFor(() => expect(rowElements().length).toBeGreaterThan(0));
        expect(rowElements().length).toBeLessThan(60);

        const list = screen.getByRole("listbox");
        fireEvent.scroll(list, { target: { scrollTop: 280000 } });
        await waitFor(() => expect(rowElements().length).toBeGreaterThan(0));
        expect(rowElements().length).toBeLessThan(60);
    });

    it("loads the last server page first for numbers and symbols before accented names", async () => {
        const items = [
            contact(1, "A", "Åsa Lind"),
            ...Array.from({ length: 200 }, (_, index) => contact(index + 2, "M")),
            contact(202, "#", "9 Studio"),
            contact(203, "#", "! Studio"),
        ];
        const server = serve({ items });
        renderModal();
        await openDialog();
        await screen.findByText("9 Studio");
        expect(rowElements().slice(0, 3).map((row) => row.dataset.letter)).toEqual(["#", "#", "A"]);
        expect(rowElements()[1]).toHaveTextContent("! Studio");
        expect(rowElements()[2]).toHaveTextContent("Åsa Lind");
        expect(screen.getByTestId("contacts-sticky-letter")).toHaveTextContent("#");
        expect(server.callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`).some(
            (call) => call.url.includes("offset=200"),
        )).toBe(true);
        const slider = screen.getByRole("slider");
        expect(slider).toHaveAttribute("aria-valuetext", "Numbers and symbols, 2 contacts");
        fireEvent.keyDown(slider, { key: "ArrowDown" });
        expect(screen.getByTestId("contacts-sticky-letter")).toHaveTextContent("A");
        fireEvent.keyDown(slider, { key: "Home" });
        expect(screen.getByTestId("contacts-sticky-letter")).toHaveTextContent("#");
        fireEvent.click(rowElements()[1] as HTMLElement);
        expect(await screen.findByText("About ct_00203")).toBeVisible();
    });

    it("jumps the index to a letter whose page has not been loaded yet", async () => {
        const items = [
            ...Array.from({ length: 150 }, (_, index) => contact(index, "A")),
            ...Array.from({ length: 100 }, (_, index) =>
                contact(150 + index, "M", `Mira ${String(index).padStart(3, "0")}`),
            ),
        ];
        const server = serve({ items });
        renderModal();
        await openDialog();
        await waitFor(() => expect(rowElements().length).toBeGreaterThan(0));

        const index = screen.getByTestId("contacts-letter-index");
        fireEvent.click(index.querySelector("[data-letter='M']") as HTMLElement);

        const list = screen.getByTestId("contacts-list-scroll");
        expect(list.scrollTop).toBe(150 * 56 + 28);
        await waitFor(() =>
            expect(
                server
                    .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
                    .some((call) => call.url.includes("offset=100")),
            ).toBe(true),
        );
        expect(await screen.findByText("Mira 000")).toBeInTheDocument();
    });

    it("handles the full keyboard flow and traps focus inside the modal", async () => {
        const user = userEvent.setup();
        const alice = contact(1, "A", "Alice Novak");
        const bruno = contact(2, "B", "Bruno Meyer");
        serve({ items: [alice, bruno] });
        renderModal({ initialOpen: false });

        const trigger = screen.getByRole("button", { name: "Open contacts modal" });
        await user.click(trigger);
        await openDialog();
        await screen.findByText("Alice Novak");
        await waitFor(() => expect(rowElements().length).toBe(2));

        const list = screen.getByRole("listbox");
        list.focus();
        fireEvent.keyDown(list, { key: "ArrowDown" });
        const firstId = list.getAttribute("aria-activedescendant");
        expect(firstId).toBeTruthy();
        expect(document.getElementById(firstId ?? "")).toHaveTextContent("Alice Novak");
        fireEvent.keyDown(list, { key: "ArrowDown" });
        const secondId = list.getAttribute("aria-activedescendant");
        expect(secondId).not.toBe(firstId);
        expect(document.getElementById(secondId ?? "")).toHaveTextContent("Bruno Meyer");

        for (let step = 0; step < 30; step += 1) {
            await user.tab();
            const dialog = screen.getByRole("dialog");
            expect(dialog.contains(document.activeElement)).toBe(true);
        }

        list.focus();
        fireEvent.keyDown(list, { key: "ArrowUp" });
        fireEvent.keyDown(list, { key: "Enter" });
        expect(await screen.findByText("About ct_00001")).toBeInTheDocument();

        await user.keyboard("{Escape}");
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(trigger).toHaveFocus();
    });

    it("closes the modal with the close button and returns focus to the trigger", async () => {
        const user = userEvent.setup();
        serve({ items: [contact(1, "A", "Alice Novak")] });
        renderModal({ initialOpen: false });
        const trigger = screen.getByRole("button", { name: "Open contacts modal" });
        await user.click(trigger);
        await openDialog();
        await screen.findByText("Alice Novak");
        const close = screen.getByRole("button", { name: enUSContacts.closeDialog });
        fireEvent.click(close);
        await waitFor(() => expect(screen.queryByRole("dialog")).toBeNull());
        expect(trigger).toHaveFocus();
    });

    it("shows the loading skeleton before the first response", async () => {
        serve({ items: [contact(1, "A", "Alice Novak")] });
        const gate = gateFirstContactsRequest();
        renderModal();
        const dialog = await openDialog();
        expect(
            dialog.querySelector(".poph-contact-states__loading[aria-busy='true']"),
        ).not.toBeNull();
        expect(within(dialog).getAllByText(enUSContacts.loading).length).toBeGreaterThan(0);
        gate.release();
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
    });

    it("shows the first sync state while the initial list is being built", async () => {
        serve({
            items: [],
            sync: { state: "syncing", last_completed_at: null, total: 0, hidden: 0, error_code: null },
        });
        renderModal();
        const dialog = await openDialog();
        expect(within(dialog).getAllByText(enUSContacts.syncing).length).toBeGreaterThan(0);
        expect(document.querySelector(".poph-contact-states__syncing")).not.toBeNull();
        expect(within(dialog).queryByText(enUSContacts.emptyChannel)).toBeNull();
        expect(within(dialog).queryByRole("button", { name: enUSContacts.syncNow })).toBeNull();
    });

    it("shows the empty channel explanation and syncs only for writers", async () => {
        const server = serve({
            items: [],
            sync: { state: "never", last_completed_at: null, total: 0, hidden: 0, error_code: null },
        });
        const view = renderModal({ canWrite: true });
        const dialog = await openDialog();
        expect(await within(dialog).findByText(enUSContacts.emptyChannel)).toBeInTheDocument();
        expect(within(dialog).queryByTestId("contacts-invite")).toBeNull();
        const syncButton = within(dialog).getByRole("button", { name: enUSContacts.syncNow });
        fireEvent.click(syncButton);
        await waitFor(() =>
            expect(
                server.callsFor("POST", `/admin/v1/orgs/${ORG}/contacts/sync`),
            ).toHaveLength(1),
        );
        expect(
            server.callsFor("POST", `/admin/v1/orgs/${ORG}/contacts/sync`)[0]?.body,
        ).toEqual({ integration_id: INTEGRATION });
        view.unmount();

        serve({
            items: [],
            sync: { state: "never", last_completed_at: null, total: 0, hidden: 0, error_code: null },
        });
        renderModal({ canWrite: false });
        const readDialog = await openDialog();
        expect(await within(readDialog).findByText(enUSContacts.emptyChannel)).toBeInTheDocument();
        expect(
            within(readDialog).queryByRole("button", { name: enUSContacts.syncNow }),
        ).toBeNull();
    });

    it("shows the no-results state with the term and clears the search", async () => {
        serve({ items: [contact(1, "A", "Alice Novak")] });
        renderModal();
        await openDialog();
        await screen.findByText("Alice Novak");
        const searchBox = screen.getByRole("searchbox", { name: enUSContacts.searchLabel });
        fireEvent.change(searchBox, { target: { value: "zzz" } });
        expect(
            await screen.findByText("No contacts found for “zzz”.", {}, { timeout: 3000 }),
        ).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: enUSContacts.clearSearch }));
        await waitFor(() => expect(searchBox).toHaveValue(""));
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
    });

    it("searches ignoring case and accents and accepts a phone fragment", async () => {
        const asa = contact(1, "A", "Åsa Lind");
        const bruno = contact(2, "B", "Bruno Meyer");
        const server = serve({ items: [asa, bruno] });
        renderModal();
        await openDialog();
        await screen.findByText("Bruno Meyer");
        const searchBox = screen.getByRole("searchbox", { name: enUSContacts.searchLabel });
        fireEvent.change(searchBox, { target: { value: "ASA" } });
        expect(await screen.findByText("Åsa Lind", {}, { timeout: 3000 })).toBeInTheDocument();
        await waitFor(() =>
            expect(
                server
                    .callsFor("GET", `/admin/v1/orgs/${ORG}/contacts?`)
                    .some((call) => call.url.includes("q=ASA")),
            ).toBe(true),
        );
        fireEvent.change(searchBox, { target: { value: "000002" } });
        expect(await screen.findByText("Bruno Meyer", {}, { timeout: 3000 })).toBeInTheDocument();
    });

    it("shows the load error and retries the failed request", async () => {
        serve({
            items: [contact(1, "A", "Alice Novak")],
            failList: (_call, count) =>
                count === 1 ? apiError(500, "boom", "The list could not be read.") : null,
        });
        renderModal();
        await openDialog();
        expect(await screen.findByText(enUSContacts.loadError)).toBeInTheDocument();
        expect(screen.queryByText("The list could not be read.")).toBeNull();
        fireEvent.click(screen.getByRole("button", { name: enUSContacts.retry }));
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
    });

    it("shows the disconnected notice with the last update date and reconnects for writers", async () => {
        const source: ContactSource = { ...SOURCE, connection_state: "disconnected" };
        const onReconnect = vi.fn();
        serve({ items: [contact(1, "A", "Alice Novak")] });
        renderModal({ source, onReconnect });
        await openDialog();
        await screen.findByText("Alice Novak");
        expect(screen.queryByRole("button", { name: enUSContacts.syncNow })).toBeNull();
        const date = formatContactDateTime(NOW, "en-US");
        expect(
            screen.getByText(`This channel is disconnected. Last updated: ${date}.`),
        ).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: enUSContacts.reconnect }));
        expect(onReconnect).toHaveBeenCalledTimes(1);
        cleanup();

        serve({ items: [contact(1, "A", "Alice Novak")] });
        renderModal({ source, canWrite: false, onReconnect });
        await openDialog();
        await screen.findByText("Alice Novak");
        expect(
            screen.getByText(`This channel is disconnected. Last updated: ${date}.`),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: enUSContacts.reconnect })).toBeNull();
    });

    it("shows the many-unnamed hint with the hidden total", async () => {
        serve({
            items: [contact(1, "A", "Alice Novak")],
            sync: { state: "ok", last_completed_at: NOW, total: 1, hidden: 7, error_code: null },
        });
        const onReconnect = vi.fn();
        renderModal({ onReconnect });
        await openDialog();
        await screen.findByText("Alice Novak");
        expect(
            screen.getByText(
                "To bring back the names saved on the phone, reconnect this channel with the QR code.",
            ),
        ).toBeInTheDocument();
        expect(screen.getByText("7 hidden")).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: enUSContacts.reconnect }));
        expect(onReconnect).toHaveBeenCalledTimes(1);
    });

    it("shows the sync failure state and retries it for writers only", async () => {
        const failure: ContactSyncState = {
            state: "error",
            last_completed_at: null,
            total: 1,
            hidden: 0,
            error_code: "evolution_unavailable",
        };
        const server = serve({ items: [contact(1, "A", "Alice Novak")], sync: failure });
        renderModal({ canWrite: true });
        await openDialog();
        await screen.findByText("Alice Novak");
        expect(screen.getAllByText(enUSContacts.stateError).length).toBeGreaterThan(0);
        expect(screen.queryByText("evolution_unavailable")).toBeNull();
        fireEvent.click(screen.getByRole("button", { name: enUSContacts.retry }));
        await waitFor(() =>
            expect(
                server.callsFor("POST", `/admin/v1/orgs/${ORG}/contacts/sync`),
            ).toHaveLength(1),
        );
        cleanup();

        serve({ items: [contact(1, "A", "Alice Novak")], sync: failure });
        renderModal({ canWrite: false });
        await openDialog();
        await screen.findByText("Alice Novak");
        expect(screen.queryByText("evolution_unavailable")).toBeNull();
        expect(screen.queryByRole("button", { name: enUSContacts.retry })).toBeNull();
        expect(screen.queryByRole("button", { name: enUSContacts.syncNow })).toBeNull();
    });

    it("shows the paused and synced states and hides the top sync action from readers", async () => {
        serve({
            items: [contact(1, "A", "Alice Novak")],
            sync: { state: "paused", last_completed_at: NOW, total: 1, hidden: 0, error_code: null },
        });
        renderModal({ canWrite: true });
        await openDialog();
        await screen.findByText("Alice Novak");
        expect(screen.getByText(enUSContacts.statePaused)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: enUSContacts.syncNow })).toBeInTheDocument();
        cleanup();

        serve({
            items: [contact(1, "A", "Alice Novak")],
            sync: { state: "ok", last_completed_at: NOW, total: 1, hidden: 0, error_code: null },
        });
        renderModal({ canWrite: false });
        await openDialog();
        await screen.findByText("Alice Novak");
        expect(screen.queryByRole("button", { name: enUSContacts.syncNow })).toBeNull();
        expect(
            screen.getByText((content) => content.startsWith(enUSContacts.stateOk)),
        ).toBeInTheDocument();
    });

    it("shows the list only on narrow screens and opens details with a back button", async () => {
        vi.stubGlobal("matchMedia", (query: string) => ({
            matches: query.includes("max-width: 780px"),
            media: query,
            onchange: null,
            addEventListener: vi.fn(),
            removeEventListener: vi.fn(),
            addListener: vi.fn(),
            removeListener: vi.fn(),
            dispatchEvent: vi.fn(),
        }));
        serve({ items: [contact(1, "A", "Alice Novak")] });
        renderModal();
        await openDialog();
        await waitFor(() => expect(rowElements().length).toBe(1));
        expect(screen.queryByTestId("contacts-details-pane")).toBeNull();
        fireEvent.click(rowElements()[0] as HTMLElement);
        expect(await screen.findByText("About ct_00001")).toBeInTheDocument();
        expect(screen.queryByRole("listbox")).toBeNull();
        const pane = screen.getByTestId("contacts-details-pane");
        expect(pane).toHaveFocus();
        fireEvent.keyDown(pane, { key: "Tab" });
        expect(screen.getByRole("button", { name: enUSContacts.back })).toHaveFocus();
        fireEvent.click(screen.getByRole("button", { name: enUSContacts.back }));
        expect(await screen.findByText("Alice Novak")).toBeInTheDocument();
        await waitFor(() => expect(screen.getByRole("listbox")).toHaveFocus());
        expect(screen.queryByTestId("contacts-details-pane")).toBeNull();
    });

    it("shows the modal texts in Brazilian Portuguese", async () => {
        setLocale("pt-BR");
        serve({ items: [] });
        renderModal();
        const dialog = await screen.findByRole("dialog", { name: "Contatos · Fictional Store" });
        await waitForModalFocus();
        expect(await within(dialog).findByText(ptBRContacts.emptySyncedChannel)).toBeInTheDocument();
        expect(
            within(dialog).getByRole("searchbox", { name: ptBRContacts.searchLabel }),
        ).toBeInTheDocument();
        expect(
            within(dialog).getByRole("button", { name: ptBRContacts.syncNow }),
        ).toBeInTheDocument();
    });
});
