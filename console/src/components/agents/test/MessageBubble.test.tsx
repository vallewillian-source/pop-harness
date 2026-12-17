import { describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { AgentBubble, ClientBubble, type FileActions } from "./MessageBubble";

const ACTIONS: FileActions = {
    downloading: null,
    onView: vi.fn(),
    onDownload: vi.fn(),
};

describe("MessageBubble", () => {
    it("renders agent text as markdown", () => {
        render(
            <AgentBubble
                text={"The deadline is **5 business days**.\n\n- Monday\n- Tuesday"}
                files={[]}
                actions={ACTIONS}
                indicators={null}
            />,
        );
        expect(screen.getByText("5 business days").tagName).toBe("STRONG");
        expect(screen.getAllByRole("listitem").length).toBeGreaterThanOrEqual(2);
    });

    it("keeps client text literal", () => {
        render(<ClientBubble text={"I want **this** literal"} at={1700000000000} files={[]} actions={ACTIONS} />);
        expect(screen.getByText("I want **this** literal")).toBeInTheDocument();
        expect(screen.queryByRole("strong")).toBeNull();
    });
});
