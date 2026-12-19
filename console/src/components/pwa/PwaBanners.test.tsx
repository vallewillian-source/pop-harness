import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { translate } from "../../i18n";
import { INSTALL_DISMISSED_KEY, InstallBanner, type InstallPromptEvent } from "./PwaBanners";

beforeEach(() => {
    window.localStorage.clear();
});

afterEach(() => {
    vi.unstubAllGlobals();
    window.localStorage.clear();
});

describe("InstallBanner", () => {
    it("stays hidden until the browser announces the install prompt", () => {
        const { container } = render(<InstallBanner />);
        expect(container).toBeEmptyDOMElement();
    });

    it("installs and dismisses the prompt once accepted", async () => {
        render(<InstallBanner />);
        const prompt = vi.fn(async () => undefined);
        const event = new Event("beforeinstallprompt", { cancelable: true }) as InstallPromptEvent;
        event.prompt = prompt;
        event.userChoice = Promise.resolve({ outcome: "accepted", platform: "web" });

        act(() => {
            window.dispatchEvent(event);
        });

        expect(screen.getByText(translate("pwa.installPrompt"))).toBeInTheDocument();
        fireEvent.click(screen.getByRole("button", { name: translate("pwa.installAction") }));

        await waitFor(() => {
            expect(screen.queryByText(translate("pwa.installPrompt"))).toBeNull();
        });
        expect(prompt).toHaveBeenCalledOnce();
        expect(window.localStorage.getItem(INSTALL_DISMISSED_KEY)).toBe("true");
    });
});
