import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import { InternalChat } from "./InternalChat";

function build(path: string) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox/internal" element={<InternalChat />} />
            </Routes>
        </MemoryRouter>,
    );
}

describe("Internal chat placeholder", () => {
    it("renders the internal chat placeholder", () => {
        build("/orgs/org_1/inbox/internal");

        expect(
            screen.getByRole("heading", { level: 1, name: "Internal chat" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Internal chat under construction")).toBeInTheDocument();
    });
});
