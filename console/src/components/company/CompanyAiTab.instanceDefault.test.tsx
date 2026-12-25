import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { FakeServer } from "../../testing/server";
import type { Org } from "../../api/client";
import { CompanyAiTab } from "./CompanyAiTab";

const ORG = "org_1";

const org = {
    id: ORG,
    name: "Aurora Clinic",
    slug: "aurora-clinic",
    status: "active",
    config: {},
    version: 1,
    created_at: 1,
    updated_at: 1,
} as Org;

function agentRow(id: string, provider: string, model: string) {
    return {
        id,
        org_id: ORG,
        name: `Agent ${id}`,
        slug: id,
        description: "",
        status: "active",
        default_department_id: null,
        human_handoff_department_id: null,
        provider,
        model,
        version: 1,
        created_at: 1,
        updated_at: 1,
    };
}

describe("CompanyAiTab instance default", () => {
    it("shows the instance default model for assistants with an empty model", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: {
                    llm: { configured: true, default_model: "gemini-instance-default" },
                    search: { ready: true },
                    handoff: { native_tool: true },
                    contacts: { available: true },
                },
            })
            .respond("GET", `/admin/v1/orgs/${ORG}/agents`, {
                status: 200,
                body: { items: [agentRow("ag_1", "", "")] },
            })
            .install();

        render(
            <MemoryRouter>
                <CompanyAiTab org={org} advanced={false} />
            </MemoryRouter>,
        );

        expect(
            await screen.findAllByText("Instance default (gemini-instance-default)"),
        ).not.toHaveLength(0);
        expect(screen.getByText("Configured by the installation")).toBeInTheDocument();
    });
});
