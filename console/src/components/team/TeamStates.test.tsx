import { cleanup, fireEvent, render, screen, within } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { SofaButton } from "@sofacoding/sofa-ui";
import { TeamEmpty, TeamFilteredEmpty } from "./TeamStates";

afterEach(() => {
    cleanup();
});

describe("team empty state", () => {
    it("invites the user to create the first department with a page tone", () => {
        const create = vi.fn();
        render(
            <TeamEmpty
                action={
                    <SofaButton variant="primary" onClick={create}>
                        Create first department
                    </SofaButton>
                }
            />,
        );

        const region = screen.getByRole("region", { name: "No departments yet" });
        expect(region).toHaveAttribute("data-tone", "page");
        const status = within(region).getByRole("status");
        expect(
            within(status).getByRole("heading", { level: 2, name: "No departments yet" }),
        ).toBeInTheDocument();
        expect(
            within(status).getByText(/Departments receive conversations handed to a person/),
        ).toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Create first department" }));
        expect(create).toHaveBeenCalledTimes(1);
    });

    it("reports an empty filter with a result tone and keeps the clear action", () => {
        const clear = vi.fn();
        render(<TeamFilteredEmpty onClear={clear} />);

        const region = screen.getByRole("region", {
            name: "No department matches these filters",
        });
        expect(region).toHaveAttribute("data-tone", "result");
        expect(screen.getByText("Adjust the search or the status to see other departments.")).toBeInTheDocument();

        fireEvent.click(screen.getByRole("button", { name: "Clear filters" }));
        expect(clear).toHaveBeenCalledTimes(1);
    });
});
