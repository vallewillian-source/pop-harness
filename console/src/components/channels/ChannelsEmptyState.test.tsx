import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { setLocale } from "../../i18n";
import { channels as ptBRChannels } from "../../i18n/pt-BR/channels";
import { ChannelsEmptyState, type ChannelsEmptyStateProps } from "./ChannelsEmptyState";

function handlers() {
    return {
        onConnect: vi.fn(),
        onCreateAssistant: vi.fn(),
        onElement: vi.fn(),
    };
}

function mount(props: Partial<ChannelsEmptyStateProps> = {}) {
    const calls = handlers();
    render(<ChannelsEmptyState hasAssistant canWrite {...calls} {...props} />);
    return calls;
}

afterEach(() => {
    cleanup();
    act(() => setLocale("en-US"));
});

describe("channels empty state", () => {
    it("invites a user with an assistant to connect the first channel", () => {
        const calls = mount();

        const status = screen.getByRole("status");
        expect(status).toHaveAttribute("aria-live", "polite");
        expect(
            within(status).getByRole("heading", { level: 2, name: "Connect your first channel" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("region", { name: "Connect your first channel" })).toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Connect channel" }));
        expect(calls.onConnect).toHaveBeenCalledTimes(1);
        expect(calls.onCreateAssistant).not.toHaveBeenCalled();
    });

    it("lists the real channel types and links only the ones the Console can start", () => {
        const calls = mount();

        const list = screen.getByRole("list", { name: "Pick where to start" });
        expect(
            within(list)
                .getAllByRole("listitem")
                .map((item) => item.querySelector(".poph-list-empty__option-name")?.textContent),
        ).toEqual(["WhatsApp", "Site (Web chat)", "Element"]);

        const buttons = within(list).getAllByRole("button");
        expect(buttons.map((button) => button.textContent)).toEqual([
            expect.stringContaining("WhatsApp"),
            expect.stringContaining("Element"),
        ]);

        fireEvent.click(within(list).getByRole("button", { name: /WhatsApp/ }));
        expect(calls.onConnect).toHaveBeenCalledTimes(1);
        fireEvent.click(within(list).getByRole("button", { name: /Element/ }));
        expect(calls.onElement).toHaveBeenCalledTimes(1);
    });

    it("explains the three real steps of the connection flow", () => {
        mount();

        const steps = screen.getByRole("list", { name: "How it works" });
        expect(within(steps).getAllByRole("listitem")).toHaveLength(3);
        expect(within(steps).getByText("Choose who answers")).toBeInTheDocument();
        expect(within(steps).getByText("Connect WhatsApp")).toBeInTheDocument();
        expect(within(steps).getByText("Run a test")).toBeInTheDocument();
    });

    it("sends a user without an assistant to create one and keeps the list as a preview", () => {
        const calls = mount({ hasAssistant: false });

        expect(
            screen.getByRole("heading", { level: 2, name: "Create an assistant to connect channels" }),
        ).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: "Connect channel" })).toBeNull();

        const preview = screen.getByRole("list", { name: "Channels you will be able to connect" });
        expect(within(preview).getAllByRole("listitem")).toHaveLength(3);
        expect(within(preview).queryByRole("button")).toBeNull();

        fireEvent.click(screen.getByRole("button", { name: "Create assistant" }));
        expect(calls.onCreateAssistant).toHaveBeenCalledTimes(1);
        expect(calls.onConnect).not.toHaveBeenCalled();
        expect(within(screen.getByRole("list", { name: "How it works" })).getByText("Create an assistant")).toBeInTheDocument();
    });

    it("hides every action from a user who cannot write and asks for an administrator", () => {
        mount({ canWrite: false });

        expect(screen.queryByRole("button")).toBeNull();
        expect(
            within(screen.getByRole("status")).getByText("Ask an administrator to connect a channel."),
        ).toBeInTheDocument();
    });

    it("asks for an administrator to create the assistant when nobody can write and none exists", () => {
        mount({ hasAssistant: false, canWrite: false });

        expect(screen.queryByRole("button")).toBeNull();
        expect(
            within(screen.getByRole("status")).getByText("Ask an administrator to create an assistant."),
        ).toBeInTheDocument();
    });

    it("renders in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount();

        expect(
            screen.getByRole("heading", { level: 2, name: ptBRChannels.emptyConnectTitle }),
        ).toBeInTheDocument();
        expect(screen.getByText(ptBRChannels.emptyConnectDescription)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: ptBRChannels.emptyConnectAction })).toBeInTheDocument();
        expect(screen.getByRole("list", { name: ptBRChannels.emptyOptionsTitle })).toBeInTheDocument();
        expect(screen.getByRole("list", { name: ptBRChannels.emptyStepsTitle })).toBeInTheDocument();
    });

    it("renders the no-assistant state and the read-only note in Brazilian Portuguese", () => {
        act(() => setLocale("pt-BR"));
        mount({ hasAssistant: false, canWrite: false });

        expect(
            screen.getByRole("heading", { level: 2, name: ptBRChannels.emptyNoAssistantTitle }),
        ).toBeInTheDocument();
        expect(screen.getByText(ptBRChannels.emptyNoAssistantReadOnly)).toBeInTheDocument();
    });
});
