import { afterEach, describe, expect, it, vi } from "vitest";
import { act, cleanup, render, screen } from "@testing-library/react";
import type { Org } from "../api/client";
import { AgentsPageHeader } from "../components/agents/list/AgentsPageHeader";
import { CatalogHeader } from "../components/catalog/CatalogHeader";
import { ChannelsHeader } from "../components/channels/ChannelsHeader";
import { CompanyHeader } from "../components/company/CompanyHeader";
import { KnowledgeHeader } from "../components/knowledge/KnowledgeHeader";
import { TeamHeader } from "../components/team/TeamHeader";
import { setLocale, translate } from "../i18n";

afterEach(() => {
    cleanup();
    act(() => setLocale("en-US"));
});

const ORG = {
    id: "org_1",
    name: "Acme",
    slug: "acme-slug",
    status: "active",
    version: 1,
    config: {},
    created_at: 0,
    updated_at: 0,
} as unknown as Org;

function knowledge(total = 2) {
    return render(
        <KnowledgeHeader
            total={total}
            onUpload={vi.fn()}
            onSite={vi.fn()}
            onQuestion={vi.fn()}
            onEmptyGroup={vi.fn()}
        />,
    );
}

function onlyHeader(container: HTMLElement): HTMLElement {
    const headers = container.querySelectorAll("header.poph-page-header");
    expect(headers).toHaveLength(1);
    const header = headers[0] as HTMLElement;
    expect(header.querySelector("p")).toBeNull();
    expect(header.querySelector(".sofa-count-chip")).toBeNull();
    return header;
}

describe("screen headers", () => {
    it("titles every screen with its side menu name", () => {
        act(() => setLocale("pt-BR"));
        const cases: [string, () => ReturnType<typeof render>][] = [
            ["Assistentes", () => render(<AgentsPageHeader total={0} onNew={vi.fn()} />)],
            ["Base de conhecimento", () => knowledge(0)],
            [
                "Canais",
                () =>
                    render(
                        <ChannelsHeader
                            total={0}
                            advanced={false}
                            canConnect={false}
                            onConnectWhatsapp={vi.fn()}
                            onOpenSite={vi.fn()}
                            onOpenElement={vi.fn()}
                            onOpenElementAdvanced={vi.fn()}
                        />,
                    ),
            ],
            [
                "Catálogo",
                () =>
                    render(
                        <CatalogHeader
                            tab="products"
                            productCount={0}
                            categoryCount={0}
                            action={null}
                            onChangeTab={vi.fn()}
                        />,
                    ),
            ],
            ["Departamentos", () => render(<TeamHeader total={0} onNew={vi.fn()} />)],
            [
                "Empresa",
                () =>
                    render(
                        <CompanyHeader
                            org={ORG}
                            tab="data"
                            onChangeTab={vi.fn()}
                            admin={false}
                            advanced={false}
                        />,
                    ),
            ],
        ];

        for (const [title, mount] of cases) {
            const view = mount();
            onlyHeader(view.container);
            expect(screen.getByRole("heading", { level: 1 })).toHaveTextContent(
                new RegExp(`^${title}$`),
            );
            cleanup();
        }
        expect(translate("shell.navKnowledge")).toBe("Base de conhecimento");
    });

    it("keeps one primary menu in the knowledge header, without a New group button", () => {
        const view = knowledge(3);
        const header = onlyHeader(view.container);

        expect(screen.getByRole("heading", { level: 1, name: "Knowledge base" })).toBeInTheDocument();
        expect(screen.getByText("3 groups")).toBeInTheDocument();
        expect(header.querySelectorAll("button")).toHaveLength(1);
        expect(screen.getByRole("button", { name: "Add knowledge" })).toBeInTheDocument();
        expect(screen.queryByRole("button", { name: /new group/i })).toBeNull();
    });

    it("counts departments in the team header", () => {
        render(<TeamHeader total={1} onNew={vi.fn()} />);

        expect(screen.getByText("1 department")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "New department" })).toBeInTheDocument();
    });

    it("leaves the catalog count to the tabs", () => {
        const view = render(
            <CatalogHeader
                tab="products"
                productCount={5}
                categoryCount={3}
                action={null}
                onChangeTab={vi.fn()}
            />,
        );
        const header = onlyHeader(view.container);

        expect(header.querySelector(".poph-page-header__count")).toBeNull();
        expect(header.querySelector(".poph-page-header__tabs")).not.toBeNull();
        expect(screen.getByRole("tab", { name: "Products 5" })).toBeInTheDocument();
    });

    it("shows the company slug only in advanced mode and the status only when not active", () => {
        const view = render(
            <CompanyHeader org={ORG} tab="data" onChangeTab={vi.fn()} admin advanced={false} />,
        );
        const header = onlyHeader(view.container);
        expect(header.querySelector(".poph-page-header__meta")).toBeNull();
        expect(screen.queryByText("acme-slug")).toBeNull();
        expect(screen.queryByText("Active")).toBeNull();
        cleanup();

        render(
            <CompanyHeader
                org={{ ...ORG, status: "inactive" }}
                tab="data"
                onChangeTab={vi.fn()}
                admin
                advanced
            />,
        );
        expect(screen.getByText("acme-slug")).toBeInTheDocument();
        expect(screen.getByText("Inactive")).toBeInTheDocument();
    });

    it("shows the channel count and keeps Element details for advanced mode", () => {
        render(
            <ChannelsHeader
                total={2}
                advanced
                canConnect
                onConnectWhatsapp={vi.fn()}
                onOpenSite={vi.fn()}
                onOpenElement={vi.fn()}
                onOpenElementAdvanced={vi.fn()}
            />,
        );

        expect(screen.getByText("2 channels")).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Matrix details" })).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Connect channel" })).toBeInTheDocument();
    });
});
