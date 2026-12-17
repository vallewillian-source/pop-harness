import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, useLocation } from "react-router-dom";
import { GuardChangesProvider } from "../GuardChanges";
import { DEFAULT_UI_CONFIG, type UiConfig } from "../../ui/config";
import { UiConfigProvider } from "../../ui/UiConfigProvider";
import { ConsoleModeProvider } from "./mode";
import { GlobalSearch } from "./GlobalSearch";

const ORGS = [
    { id: "org_1", name: "Clinica Aurora", slug: "clinica-aurora" },
    { id: "org_2", name: "Old Market", slug: "old-market" },
];

const state = vi.hoisted(() => ({
    moduleDiscoveries: {} as Record<string, { status: string }>,
    popFlowAvailable: false,
}));

vi.mock("../../extensions/modules/ModuleProvider", () => ({
    useModules: () => ({
        orgId: "org_1",
        enabled: Object.keys(state.moduleDiscoveries).length > 0,
        discoveries: state.moduleDiscoveries,
        getDiscovery: (moduleId: string) => state.moduleDiscoveries[moduleId] ?? null,
        refresh: () => undefined,
        request: async () => {
            throw new Error("disabled");
        },
        moduleLoader: async () => {
            throw new Error("disabled");
        },
        openCase: async () => undefined,
    }),
}));

vi.mock("../../extensions/popFlow", () => ({
    usePopFlow: () => ({ available: state.popFlowAvailable }),
}));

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

function LocationProbe() {
    const { pathname } = useLocation();
    return <output data-testid="location-probe">{pathname}</output>;
}

function configuredUi(): UiConfig {
    return {
        ...DEFAULT_UI_CONFIG,
        pop_flow: true,
        pop_flow_label: { "en-US": "Workflow Studio" },
        modules: [
            {
                id: "sample-shows",
                route: "sample-shows",
                label: { "en-US": "Sample Shows", "pt-BR": "Amostras" },
                icon: "calendar",
                assets: "/_sample-shows/",
                api: "/v1/sample-shows/",
                credential: "session",
                section: "management",
            },
        ],
    };
}

function configuredBuild(config: UiConfig) {
    vi.stubGlobal(
        "fetch",
        vi.fn(
            async () =>
                new Response(JSON.stringify(config), {
                    status: 200,
                    headers: { "Content-Type": "application/json" },
                }),
        ),
    );
    return render(
        <MemoryRouter initialEntries={["/orgs/org_1/inicio"]}>
            <UiConfigProvider initialConfig={config}>
                <ConsoleModeProvider>
                    <GuardChangesProvider>
                        <GlobalSearch orgs={ORGS} orgId="org_1" variant="panel" />
                        <LocationProbe />
                    </GuardChangesProvider>
                </ConsoleModeProvider>
            </UiConfigProvider>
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

afterEach(() => {
    vi.unstubAllGlobals();
});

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

describe("GlobalSearch configured entries", () => {
    beforeEach(() => {
        state.popFlowAvailable = false;
        state.moduleDiscoveries = {};
    });

    it("finds the builtin flow item by its host label override and navigates to its route", async () => {
        state.popFlowAvailable = true;
        configuredBuild(configuredUi());
        const { field, input } = await openAndType("WORKFLOW");

        expect(within(field).getByRole("group", { name: "Screens" })).toBeInTheDocument();
        expect(
            within(field).getByRole("option", { name: "Workflow Studio" }),
        ).toBeInTheDocument();

        fireEvent.keyDown(input, { key: "Enter" });
        await waitFor(() =>
            expect(screen.getByTestId("location-probe")).toHaveTextContent(
                "/orgs/org_1/flows",
            ),
        );
    });

    it("finds the builtin flow item by keyword when a host label overrides the default", async () => {
        state.popFlowAvailable = true;
        configuredBuild(configuredUi());
        const { field } = await openAndType("flows");

        expect(
            within(field).getByRole("option", { name: "Workflow Studio" }),
        ).toBeInTheDocument();
    });

    it("finds a ready external module by its resolved label and navigates to its route", async () => {
        state.moduleDiscoveries = { "sample-shows": { status: "ready" } };
        configuredBuild(configuredUi());
        const { field, input } = await openAndType("sample shows");

        expect(
            within(field).getByRole("option", { name: "Sample Shows" }),
        ).toBeInTheDocument();

        fireEvent.keyDown(input, { key: "Enter" });
        await waitFor(() =>
            expect(screen.getByTestId("location-probe")).toHaveTextContent(
                "/orgs/org_1/sample-shows",
            ),
        );
    });

    it("does not list the builtin flow item when it is unavailable", async () => {
        configuredBuild(configuredUi());
        const { field } = await openAndType("workflow studio");

        expect(
            within(field).queryByRole("option", { name: "Workflow Studio" }),
        ).toBeNull();
        expect(within(field).getByText(/Nothing found/)).toBeInTheDocument();
    });

    it("does not list an external module that is not ready", async () => {
        state.moduleDiscoveries = { "sample-shows": { status: "disabled" } };
        configuredBuild(configuredUi());
        const { field } = await openAndType("sample shows");

        expect(
            within(field).queryByRole("option", { name: "Sample Shows" }),
        ).toBeNull();
    });
});
