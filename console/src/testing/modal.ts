
import { waitFor } from "@testing-library/react";

export async function waitForModalFocus(): Promise<void> {
    await waitFor(() => {
        const dialog = document.querySelector('[role="dialog"]');
        if (!dialog) throw new Error("o modal ainda não abriu");
        const active = document.activeElement;
        if (!active || !dialog.contains(active)) {
            throw new Error("o foco inicial do modal ainda não foi aplicado");
        }
    });
}
