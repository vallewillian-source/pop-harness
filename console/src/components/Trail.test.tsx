
import { afterEach, describe, expect, it } from "vitest";
import { cleanup, render, screen } from "@testing-library/react";
import { MemoryRouter } from "react-router-dom";
import { Trail, trail } from "../components/Trail";
import { publishNameAgent } from "../components/nameAgent";

const ORGS = [{ id: "org_1", name: "Aurora Clinic" }];

afterEach(() => {
    cleanup();
    window.localStorage.removeItem("poph-console.locale");
});

describe("trail (function)", () => {
    it("on an assistant route there are three steps: organization, assistant and tab", () => {
        const crumbs = trail("/orgs/org_1/agents/agt_1/instructions", ORGS, "Bia");

        expect(crumbs.map((crumb) => crumb.label)).toEqual([
            "Aurora Clinic",
            "Bia",
            "Instructions",
        ]);
        expect(crumbs[0]?.to).toBe("/orgs/org_1");
        expect(crumbs[1]?.to).toBe("/orgs/org_1/agents/agt_1");
        expect(crumbs[2]?.to).toBeUndefined();
    });

    it("at the assistant root the assistant is the current crumb, with no link", () => {
        const crumbs = trail("/orgs/org_1/agents/agt_1", ORGS, "Bia");

        expect(crumbs.map((crumb) => crumb.label)).toEqual(["Aurora Clinic", "Bia"]);
        expect(crumbs[0]?.to).toBe("/orgs/org_1");
        expect(crumbs[1]?.to).toBeUndefined();
    });

    it("with no published name, shows Assistant instead of the name", () => {
        const crumbs = trail("/orgs/org_1/agents/agt_1/model-jev", ORGS);

        expect(crumbs.map((crumb) => crumb.label)).toEqual([
            "Aurora Clinic",
            "Assistant",
            "Model and Jev",
        ]);
    });

    it("the Test chat tab and the screens outside the assistant keep their labels", () => {
        expect(trail("/orgs/org_1/agents/agt_1/test-chat", ORGS, "Bia").map((m) => m.label)).toContain("Test chat");
        expect(trail("/orgs/org_1/structure", ORGS).map((m) => m.label)).toEqual([
            "Organizations",
            "Aurora Clinic",
            "Structure",
        ]);
        expect(trail("/orgs/org_1/operacao", ORGS).map((m) => m.label)).toEqual([
            "Organizations",
            "Aurora Clinic",
            "Instance health",
        ]);
    });

    it("the organization assistants list keeps Organizations and Assistants", () => {
        const crumbs = trail("/orgs/org_1/agents", ORGS);

        expect(crumbs.map((crumb) => crumb.label)).toEqual([
            "Organizations",
            "Aurora Clinic",
            "Assistants",
        ]);
        expect(crumbs[2]?.to).toBe("/orgs/org_1/agents");
    });
});

describe("trail (screen) with the name published by the assistant tab", () => {
    it("shows the assistant name from the URL after the tab publishes it", () => {
        publishNameAgent("agt_1", "Bia");
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/agents/agt_1/routing"]}>
                <Trail orgs={ORGS} />
            </MemoryRouter>,
        );

        expect(screen.getByText("Bia")).toBeInTheDocument();
        expect(screen.getByText("Routing")).toBeInTheDocument();
        expect(screen.queryByText("Assistant")).not.toBeInTheDocument();
    });

    it("does not show another assistant name: with another id in the URL, falls back to the Assistant label", () => {
        publishNameAgent("agt_9", "Another assistant");
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/agents/agt_1/routing"]}>
                <Trail orgs={ORGS} />
            </MemoryRouter>,
        );

        expect(screen.getByText("Assistant")).toBeInTheDocument();
        expect(screen.queryByText("Another assistant")).not.toBeInTheDocument();
    });
});

describe("short trail (assistant route) and cut priority", () => {
    const ROUTE = "/orgs/org_1/agents/agt_1/instructions";

    function build() {
        publishNameAgent("agt_1", "Bia");
        return render(
            <MemoryRouter initialEntries={[ROUTE]}>
                <Trail orgs={ORGS} />
            </MemoryRouter>,
        );
    }

    it("the three steps appear, in path order", () => {
        build();
        const steps = document.querySelectorAll(".poph-topbar__step");
        expect([...steps].map((step) => step.textContent?.replace("/", "").trim())).toEqual([
            "Aurora Clinic",
            "Bia",
            "Instructions",
        ]);
    });

    it("organization and assistant are links; the tab is the current screen", () => {
        build();
        expect(screen.getByRole("link", { name: "Aurora Clinic" })).toHaveAttribute("href", "/orgs/org_1");
        expect(screen.getByRole("link", { name: "Bia" })).toHaveAttribute("href", "/orgs/org_1/agents/agt_1");
        expect(screen.queryByRole("link", { name: "Instructions" })).not.toBeInTheDocument();
    });

    it("the current screen stays whole: marked as current, with no title and no shrinking", () => {
        build();
        const current = screen.getByText("Instructions");
        expect(current).toHaveClass("poph-topbar__current");
        expect(current).toHaveAttribute("aria-current", "page");
        expect(current).not.toHaveAttribute("title");
        expect(current.parentElement).toHaveClass("poph-topbar__step--current");
        expect((current.parentElement as HTMLElement).style.flexShrink).toBe("0");
    });

    it("the previous crumbs carry the full text in title and shrink by priority", () => {
        build();
        const steps = [...document.querySelectorAll<HTMLElement>(".poph-topbar__step")];
        expect(steps.map((step) => step.style.flexShrink)).toEqual(["2", "1", "0"]);
        expect(screen.getByText("Aurora Clinic")).toHaveAttribute("title", "Aurora Clinic");
        expect(screen.getByText("Bia")).toHaveAttribute("title", "Bia");
    });

    it("each step carries its own separator, so hiding a step leaves no loose '/'", () => {
        build();
        const steps = [...document.querySelectorAll(".poph-topbar__step")];
        expect(steps[0]?.querySelector(".poph-topbar__separator")).toBeNull();
        for (const step of steps.slice(1)) {
            expect(step.querySelector(".poph-topbar__separator")?.textContent).toBe("/");
        }
    });

    it("on a short path the last crumb is also the current one and has no title", () => {
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/structure"]}>
                <Trail orgs={ORGS} />
            </MemoryRouter>,
        );
        const current = screen.getByText("Structure");
        expect(current).toHaveAttribute("aria-current", "page");
        expect(current).not.toHaveAttribute("title");
    });
});

describe("assistant trail mark", () => {
    it("on an assistant route the trail carries the --agent mark", () => {
        render(
            <MemoryRouter initialEntries={["/orgs/org_1/agents/agt_1/instructions"]}>
                <Trail orgs={ORGS} />
            </MemoryRouter>,
        );
        expect(document.querySelector("nav.poph-topbar__trail")).toHaveClass(
            "poph-topbar__trail--agent",
        );
    });

    it("on the organization screen and the assistant list the trail has no mark", () => {
        for (const path of ["/orgs/org_1/structure", "/orgs/org_1/agents"]) {
            render(
                <MemoryRouter initialEntries={[path]}>
                    <Trail orgs={ORGS} />
                </MemoryRouter>,
            );
            expect(document.querySelector("nav.poph-topbar__trail")).not.toHaveClass(
                "poph-topbar__trail--agent",
            );
            cleanup();
        }
    });
});

describe("trail labels", () => {
    it("translates the breadcrumbs and the assistant tabs", () => {
        expect(trail("/orgs/org_1/agents/agt_1/model-jev", ORGS).map((m) => m.label)).toEqual([
            "Aurora Clinic",
            "Assistant",
            "Model and Jev",
        ]);
        expect(trail("/orgs/org_1/operacao", ORGS).map((m) => m.label)).toEqual([
            "Organizations",
            "Aurora Clinic",
            "Instance health",
        ]);

        render(
            <MemoryRouter initialEntries={["/orgs/org_1/structure"]}>
                <Trail orgs={ORGS} />
            </MemoryRouter>,
        );

        expect(screen.getByRole("navigation", { name: "Breadcrumb navigation" })).toBeInTheDocument();
        expect(screen.getByText("Structure")).toBeInTheDocument();
    });
});
