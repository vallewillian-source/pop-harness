import { render } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { AgentSaveBar } from "./AgentSaveBar";

function bar(compactClean?: boolean, dirty = false) {
    return render(
        <AgentSaveBar
            dirty={dirty}
            onSave={vi.fn()}
            onDiscard={vi.fn()}
            compactClean={compactClean}
        />,
    );
}

describe("AgentSaveBar compact clean opt-in", () => {
    it("leaves the default clean bar unchanged", () => {
        const view = bar();

        expect(view.container.querySelector(".poph-ag-save")).not.toHaveClass(
            "poph-ag-save--quiet",
        );
    });

    it("adds the quiet modifier only while clean with compactClean", () => {
        const clean = bar(true);
        expect(clean.container.querySelector(".poph-ag-save")).toHaveClass("poph-ag-save--quiet");
        clean.unmount();

        const dirty = bar(true, true);
        expect(dirty.container.querySelector(".poph-ag-save")).not.toHaveClass(
            "poph-ag-save--quiet",
        );
    });
});
