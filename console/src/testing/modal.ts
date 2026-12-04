
import { waitFor } from "@testing-library/react";

export async function waitForModalFocus(): Promise<void> {
    await waitFor(() => {
        const dialog = document.querySelector('[role="dialog"]');
        if (!dialog) throw new Error("the modal has not opened yet");
        const active = document.activeElement;
        if (!active || !dialog.contains(active)) {
            throw new Error("the modal initial focus has not been applied yet");
        }
    });
}
