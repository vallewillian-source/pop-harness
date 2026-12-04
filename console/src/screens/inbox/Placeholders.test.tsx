import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter, Route, Routes } from "react-router-dom";
import type { ReactElement } from "react";
import { ConversationView } from "./ConversationView";
import { InternalChat } from "./InternalChat";

function build(path: string, element: ReactElement) {
    return render(
        <MemoryRouter initialEntries={[path]}>
            <Routes>
                <Route path="/orgs/:orgId/inbox/:conversationId" element={element} />
                <Route path="/orgs/:orgId/inbox/internal" element={element} />
            </Routes>
        </MemoryRouter>,
    );
}

describe("Inbox placeholders", () => {
    it("renders the conversation placeholder", () => {
        build("/orgs/org_1/inbox/conv_1", <ConversationView />);

        expect(
            screen.getByRole("heading", { level: 1, name: "Conversation screen under construction" }),
        ).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Back to conversations" })).toBeInTheDocument();
    });

    it("renders the internal chat placeholder", () => {
        build("/orgs/org_1/inbox/internal", <InternalChat />);

        expect(
            screen.getByRole("heading", { level: 1, name: "Internal chat" }),
        ).toBeInTheDocument();
        expect(screen.getByText("Internal chat under construction")).toBeInTheDocument();
    });
});
