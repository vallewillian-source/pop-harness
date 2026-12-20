import { describe, expect, it } from "vitest";
import { render, screen } from "@testing-library/react";
import type { Org } from "../../api/client";
import { CompanyHeader } from "./CompanyHeader";

const ORG = {
    id: "org_1",
    name: "Aurora Clinic",
    slug: "aurora-clinic",
    status: "active",
    config: {},
    version: 1,
    created_at: 1,
    updated_at: 1,
} as Org;

function renderHeader(admin: boolean) {
    return render(
        <CompanyHeader
            org={ORG}
            tab="data"
            onChangeTab={() => undefined}
            admin={admin}
            advanced={false}
        />,
    );
}

describe("CompanyHeader MCP tab", () => {
    it("shows the MCP tab to an organization admin", () => {
        renderHeader(true);

        expect(screen.getByRole("tab", { name: "MCP" })).toBeInTheDocument();
    });

    it("hides the MCP tab from a non-admin", () => {
        renderHeader(false);

        expect(screen.queryByRole("tab", { name: "MCP" })).toBeNull();
    });
});
