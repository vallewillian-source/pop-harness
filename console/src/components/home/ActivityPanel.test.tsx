import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import type { HomeActivity } from "../shell/homeData";
import { ActivityPanel } from "./ActivityPanel";

const ORG = "org_home_activity";
const NOW = 1_800_000_000_000;

function mount(activities: HomeActivity[]) {
    return render(
        <MemoryRouter>
            <ActivityPanel orgId={ORG} activities={activities} />
        </MemoryRouter>,
    );
}

afterEach(() => {
    cleanup();
});

describe("ActivityPanel channel activity", () => {
    it("renders the phone with the no-assistant label and no avatar", () => {
        mount([
            {
                id: "channel-int_less",
                kind: "channel",
                at: NOW,
                agentName: "No assistant",
                subject: "+55 (21) 97390-0086",
            },
        ]);

        const row = screen.getByRole("button", { name: /WhatsApp connected/ });
        expect(
            within(row).getByText("+55 (21) 97390-0086 · No assistant"),
        ).toBeInTheDocument();
        expect(row.querySelector("img")).toBeNull();
        expect(row.querySelector(".sofa-avatar")).toBeNull();
    });

    it("keeps the phone-only context for a channel with an assistant", () => {
        mount([
            {
                id: "channel-int_1",
                kind: "channel",
                at: NOW,
                agentId: "agent_1",
                agentName: "Example assistant",
                subject: "+55 (21) 97390-0086",
            },
        ]);

        const row = screen.getByRole("button", { name: /WhatsApp connected/ });
        expect(within(row).getByText("+55 (21) 97390-0086")).toBeInTheDocument();
        expect(row.textContent).not.toContain("Example assistant");
    });

    it("renders the member avatar and name for a member-owned channel", () => {
        mount([
            {
                id: "channel-int_member",
                kind: "channel",
                at: NOW,
                agentName: "Alice Souza",
                memberActorId: "user:alice",
                subject: "+55 (21) 97390-0086",
            },
        ]);

        const row = screen.getByRole("button", { name: /WhatsApp connected/ });
        expect(
            within(row).getByText("+55 (21) 97390-0086 · Alice Souza"),
        ).toBeInTheDocument();
        const avatar = row.querySelector(".poph-hm-activity__icon .sofa-avatar");
        expect(avatar).not.toBeNull();
        expect(avatar?.getAttribute("style") ?? "").toContain("--pop-identity-members");
        expect(row.textContent).not.toContain("No assistant");
    });
});
