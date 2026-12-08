import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen, within } from "@testing-library/react";
import { SofaButton } from "@sofacoding/sofa-ui";
import { PageHeader, PageHeaderButtonLabel } from "./PageHeader";

afterEach(() => cleanup());

describe("PageHeader", () => {
    it("renders the title as the only h1 and nothing else by default", () => {
        const view = render(<PageHeader title="Knowledge base" />);

        const headings = screen.getAllByRole("heading", { level: 1 });
        expect(headings).toHaveLength(1);
        expect(headings[0]).toHaveTextContent(/^Knowledge base$/);

        const header = view.container.querySelector("header.poph-page-header") as HTMLElement;
        expect(header.querySelector("p")).toBeNull();
        expect(header.querySelector(".poph-page-header__count")).toBeNull();
        expect(header.querySelector(".poph-page-header__meta")).toBeNull();
        expect(header.querySelector(".poph-page-header__actions")).toBeNull();
        expect(header.querySelector(".poph-page-header__tabs")).toBeNull();
        expect(header).not.toHaveClass("poph-page-header--tabs");
    });

    it("shows the count as plain text read through its accessible label", () => {
        const view = render(<PageHeader title="Team" count={3} countLabel="3 departments" />);

        const count = view.container.querySelector(".poph-page-header__count") as HTMLElement;
        expect(count).not.toBeNull();
        expect(within(count).getByText("3")).toHaveAttribute("aria-hidden", "true");
        expect(within(count).getByText("3 departments")).toHaveClass("sofa-visually-hidden");
        expect(count.querySelector(".sofa-count-chip")).toBeNull();
    });

    it("hides the count when it is zero", () => {
        const view = render(<PageHeader title="Channels" count={0} countLabel="0 channels" />);

        expect(view.container.querySelector(".poph-page-header__count")).toBeNull();
        expect(screen.queryByText("0 channels")).toBeNull();
    });

    it("places meta next to the title and actions on the same line", () => {
        const view = render(
            <PageHeader
                title="Company"
                meta={<span>acme</span>}
                actions={<SofaButton variant="primary">Save</SofaButton>}
            />,
        );

        const row = view.container.querySelector(".poph-page-header__row") as HTMLElement;
        const heading = row.querySelector(".poph-page-header__heading") as HTMLElement;
        expect(within(heading).getByText("acme")).toBeInTheDocument();
        const actions = row.querySelector(".poph-page-header__actions") as HTMLElement;
        expect(within(actions).getByRole("button", { name: "Save" })).toBeInTheDocument();
    });

    it("renders tabs below the title line", () => {
        const view = render(<PageHeader title="Catalog" tabs={<nav aria-label="Sections" />} />);

        const header = view.container.querySelector("header.poph-page-header") as HTMLElement;
        expect(header).toHaveClass("poph-page-header--tabs");
        const tabs = header.querySelector(".poph-page-header__tabs") as HTMLElement;
        expect(within(tabs).getByRole("navigation", { name: "Sections" })).toBeInTheDocument();
        expect(header.querySelector(".poph-page-header__row")?.contains(tabs)).toBe(false);
    });
});

describe("PageHeaderButtonLabel", () => {
    it("keeps the full label as the accessible name and hides the short one", () => {
        render(
            <SofaButton variant="primary">
                <PageHeaderButtonLabel label="Connect channel" short="Connect" menu />
            </SofaButton>,
        );

        const button = screen.getByRole("button", { name: "Connect channel" });
        expect(within(button).getByText("Connect")).toHaveAttribute("aria-hidden", "true");
        expect(button.querySelector(".poph-page-header__chevron svg")).not.toBeNull();
    });

    it("renders only the label when there is no short form or menu", () => {
        render(
            <SofaButton variant="primary">
                <PageHeaderButtonLabel label="New department" />
            </SofaButton>,
        );

        const button = screen.getByRole("button", { name: "New department" });
        expect(button.querySelector(".poph-page-header__label-short")).toBeNull();
        expect(button.querySelector(".poph-page-header__label--long")).toBeNull();
        expect(button.querySelector(".poph-page-header__chevron")).toBeNull();
    });
});
