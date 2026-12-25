import { act, render, screen } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { setLocale } from "../i18n";
import { FakeServer } from "../testing/server";
import { SearchNotReadyBanner } from "./SearchNotReadyBanner";

const ORG = "org_banner";
const TITLE = "Search is not set up on this server";
const BODY =
    "Saved items will not be found until an administrator installs the search model.";

function capabilities(searchReady: boolean) {
    return {
        llm: { configured: true, default_model: "model-a" },
        search: { ready: searchReady },
        handoff: { native_tool: true },
        contacts: { available: true },
    };
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("SearchNotReadyBanner", () => {
    it("shows the persistent warning when search is not ready", () => {
        render(<SearchNotReadyBanner ready={false} />);

        expect(screen.getByText(TITLE)).toBeInTheDocument();
        expect(screen.getByText(BODY)).toBeInTheDocument();
        expect(screen.queryByRole("button")).toBeNull();
    });

    it("stays absent when search is ready", () => {
        render(<SearchNotReadyBanner ready={true} />);

        expect(screen.queryByText(TITLE)).toBeNull();
        expect(screen.queryByText(BODY)).toBeNull();
    });

    it("stays absent while the readiness is unknown, with no flash", () => {
        render(<SearchNotReadyBanner ready={null} />);

        expect(screen.queryByText(TITLE)).toBeNull();
        expect(screen.queryByText(BODY)).toBeNull();
    });

    it("loads the org capabilities and warns when search is not ready", async () => {
        new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: capabilities(false),
            })
            .install();

        render(<SearchNotReadyBanner orgId={ORG} />);

        expect(screen.queryByText(TITLE)).toBeNull();
        expect(await screen.findByText(TITLE)).toBeInTheDocument();
        expect(screen.getByText(BODY)).toBeInTheDocument();
    });

    it("loads the org capabilities and stays absent when search is ready", async () => {
        const fake = new FakeServer()
            .respond("GET", `/admin/v1/orgs/${ORG}/capabilities`, {
                status: 200,
                body: capabilities(true),
            })
            .install();

        render(<SearchNotReadyBanner orgId={ORG} />);

        await act(async () => {
            await new Promise((resolve) => setTimeout(resolve, 0));
        });
        expect(fake.calls).toHaveLength(1);
        expect(screen.queryByText(TITLE)).toBeNull();
        expect(screen.queryByText(BODY)).toBeNull();
    });

    it("does not flash while the capabilities request is pending", () => {
        vi.stubGlobal(
            "fetch",
            vi.fn(() => new Promise(() => undefined)),
        );

        render(<SearchNotReadyBanner orgId={ORG} />);

        expect(screen.queryByText(TITLE)).toBeNull();
        expect(screen.queryByText(BODY)).toBeNull();
    });

    it("shows the warning in pt-BR", () => {
        setLocale("pt-BR");
        render(<SearchNotReadyBanner ready={false} />);

        expect(
            screen.getByText("A busca não está configurada neste servidor"),
        ).toBeInTheDocument();
        expect(
            screen.getByText(
                "Os itens salvos não serão encontrados até que um administrador instale o modelo de busca.",
            ),
        ).toBeInTheDocument();
    });
});
