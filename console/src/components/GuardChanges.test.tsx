import { useEffect, useState } from "react";
import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { translate } from "../i18n";
import { ThemeProvider } from "../ui/theme";
import { GuardChangesProvider, useGuardChanges } from "./GuardChanges";

function Probe({
    action,
    save,
}: {
    action: () => void | Promise<void>;
    save: () => Promise<boolean>;
}) {
    const guard = useGuardChanges();
    const [dirty, setDirty] = useState(false);
    useEffect(() => {
        guard.register(dirty ? { dirty: true, save } : null);
    }, [dirty, guard, save]);
    return (
        <>
            <button type="button" onClick={() => setDirty(true)}>
                make dirty
            </button>
            <button type="button" onClick={() => guard.tryRun(action)}>
                run action
            </button>
            <button type="button" onClick={() => guard.tryNavigate("/destination")}>
                navigate probe
            </button>
        </>
    );
}

function build(action: () => void | Promise<void>, save: () => Promise<boolean>) {
    return render(
        <MemoryRouter initialEntries={["/origin"]}>
            <ThemeProvider>
                <GuardChangesProvider>
                    <Probe action={action} save={save} />
                    <Routes>
                        <Route path="/origin" element={<p>origin screen</p>} />
                        <Route path="/destination" element={<p>destination screen</p>} />
                    </Routes>
                </GuardChangesProvider>
            </ThemeProvider>
        </MemoryRouter>,
    );
}

function beforeUnloadPrevented(): boolean {
    const event = new Event("beforeunload", { cancelable: true });
    window.dispatchEvent(event);
    return event.defaultPrevented;
}

describe("GuardChanges deferred action", () => {
    it("runs the action at once when nothing is dirty", async () => {
        const user = userEvent.setup();
        const action = vi.fn(() => undefined);
        build(action, async () => true);

        await user.click(screen.getByRole("button", { name: "run action" }));

        expect(action).toHaveBeenCalledTimes(1);
        expect(screen.queryByText(translate("shell.unsavedTitle"))).toBeNull();
    });

    it("keeps everything unchanged when the dirty dialog is cancelled", async () => {
        const user = userEvent.setup();
        const action = vi.fn(() => undefined);
        build(action, async () => true);

        await user.click(screen.getByRole("button", { name: "make dirty" }));
        await user.click(screen.getByRole("button", { name: "run action" }));
        expect(screen.getByText(translate("shell.unsavedTitle"))).toBeInTheDocument();
        expect(action).not.toHaveBeenCalled();
        expect(beforeUnloadPrevented()).toBe(true);

        await user.click(screen.getByRole("button", { name: translate("common.cancel") }));

        expect(action).not.toHaveBeenCalled();
        expect(screen.queryByText(translate("shell.unsavedTitle"))).toBeNull();
        expect(beforeUnloadPrevented()).toBe(true);
        expect(screen.getByText("origin screen")).toBeInTheDocument();
    });

    it("runs the action after discard and no longer prompts on beforeunload", async () => {
        const user = userEvent.setup();
        const action = vi.fn(() => undefined);
        build(action, async () => true);

        await user.click(screen.getByRole("button", { name: "make dirty" }));
        await user.click(screen.getByRole("button", { name: "run action" }));
        await user.click(
            screen.getByRole("button", { name: translate("shell.unsavedDiscard") }),
        );

        expect(action).toHaveBeenCalledTimes(1);
        expect(beforeUnloadPrevented()).toBe(false);
    });

    it("saves first and runs the action only after a successful save", async () => {
        const user = userEvent.setup();
        const action = vi.fn(() => undefined);
        const save = vi.fn(async () => true);
        build(action, save);

        await user.click(screen.getByRole("button", { name: "make dirty" }));
        await user.click(screen.getByRole("button", { name: "run action" }));
        await user.click(
            screen.getByRole("button", { name: translate("shell.unsavedSaveAndLeave") }),
        );

        expect(save).toHaveBeenCalledTimes(1);
        expect(action).toHaveBeenCalledTimes(1);
        expect(beforeUnloadPrevented()).toBe(false);
    });

    it("does not run the action when saving fails", async () => {
        const user = userEvent.setup();
        const action = vi.fn(() => undefined);
        build(action, async () => false);

        await user.click(screen.getByRole("button", { name: "make dirty" }));
        await user.click(screen.getByRole("button", { name: "run action" }));
        await user.click(
            screen.getByRole("button", { name: translate("shell.unsavedSaveAndLeave") }),
        );

        expect(action).not.toHaveBeenCalled();
        expect(screen.queryByText(translate("shell.unsavedTitle"))).toBeNull();
        expect(beforeUnloadPrevented()).toBe(true);
    });

    it("still defers navigation through the same dialog", async () => {
        const user = userEvent.setup();
        build(() => undefined, async () => true);

        await user.click(screen.getByRole("button", { name: "make dirty" }));
        await user.click(screen.getByRole("button", { name: "navigate probe" }));
        expect(screen.getByText("origin screen")).toBeInTheDocument();

        await user.click(
            screen.getByRole("button", { name: translate("shell.unsavedDiscard") }),
        );

        expect(await screen.findByText("destination screen")).toBeInTheDocument();
    });
});
