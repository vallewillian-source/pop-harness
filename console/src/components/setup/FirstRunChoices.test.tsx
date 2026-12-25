import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { MemoryRouter, Route, Routes, useLocation } from "react-router-dom";
import { FirstRunChoices } from "./FirstRunChoices";
import { readExampleQuestions } from "./exampleQuestions";

type Call = { method: string; url: string; body: unknown };

function json(status: number, body: unknown): Response {
    return new Response(JSON.stringify(body), {
        status,
        headers: { "content-type": "application/json" },
    });
}

function installFetch(handler: (call: Call) => Promise<Response> | Response): Call[] {
    const calls: Call[] = [];
    vi.stubGlobal(
        "fetch",
        vi.fn(async (input: RequestInfo | URL, init?: RequestInit) => {
            const url =
                typeof input === "string"
                    ? input
                    : input instanceof URL
                      ? input.toString()
                      : input.url;
            const call = {
                method: (init?.method ?? "GET").toUpperCase(),
                url,
                body: typeof init?.body === "string" ? init.body : null,
            };
            calls.push(call);
            return handler(call);
        }),
    );
    return calls;
}

const QUESTIONS = [
    "How long is the frame warranty on a bicycle from Aurora Bikes Store?",
    "How much does the Trail Helmet cost?",
    "I want to speak to a human agent right now. Please transfer me.",
];

function exampleOrgBody(options: { created: boolean; notice?: string | null; questions?: string[] }) {
    return {
        org: {
            id: "org_example",
            name: "Aurora Bikes Store",
            slug: "aurora-bikes",
            status: "active",
            external_tenant_id: "pop-harness-example-store",
            config: {},
            version: 1,
            created_at: 1,
            updated_at: 1,
        },
        created: options.created,
        suggested_questions: options.questions ?? QUESTIONS,
        index: { knowledge_base: { agents: 1, passages: 6 }, products: { passages: 6 } },
        notice: options.notice ?? null,
    };
}

const AGENTS = {
    items: [
        {
            id: "ag_ava",
            org_id: "org_example",
            name: "Ava",
            slug: "ava",
            description: "",
            status: "active",
            default_department_id: null,
            human_handoff_department_id: null,
            version: 1,
            created_at: 1,
            updated_at: 1,
        },
    ],
    next_cursor: null,
};

function Destination() {
    const location = useLocation();
    return (
        <output data-testid="destination">
            {location.pathname}|{JSON.stringify(location.state)}
        </output>
    );
}

function build(onStartFromScratch = vi.fn()) {
    render(
        <MemoryRouter initialEntries={["/orgs"]}>
            <Routes>
                <Route
                    path="/orgs"
                    element={<FirstRunChoices onStartFromScratch={onStartFromScratch} />}
                />
                <Route
                    path="/orgs/:orgId/agents/:agentId/test-chat"
                    element={<Destination />}
                />
            </Routes>
        </MemoryRouter>,
    );
    return onStartFromScratch;
}

function exampleButton() {
    return screen.getByRole("button", { name: "Try the example company" });
}

beforeEach(() => {
    window.sessionStorage.clear();
});

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("FirstRunChoices", () => {
    it("creates the example company, stores the three questions in order and opens the agent test tab", async () => {
        const user = userEvent.setup();
        const calls = installFetch((call) => {
            if (call.method === "POST" && call.url.endsWith("/admin/v1/orgs/example")) {
                return json(201, exampleOrgBody({ created: true }));
            }
            if (call.method === "GET" && call.url.includes("/admin/v1/orgs/org_example/agents")) {
                return json(200, AGENTS);
            }
            throw new Error(`unexpected ${call.method} ${call.url}`);
        });
        build();

        expect(screen.getByRole("heading", { name: "Try the example company" })).toBeInTheDocument();
        expect(
            screen.getByText(
                "A fictional store with an assistant, articles and products. You can delete it at any time.",
            ),
        ).toBeInTheDocument();

        await user.click(exampleButton());

        const destination = await screen.findByTestId("destination");
        expect(destination.textContent).toContain("/orgs/org_example/agents/ag_ava/test-chat");
        expect(destination.textContent).toContain(QUESTIONS[0]!);
        expect(destination.textContent!.indexOf(QUESTIONS[0]!)).toBeLessThan(
            destination.textContent!.indexOf(QUESTIONS[1]!),
        );
        expect(destination.textContent!.indexOf(QUESTIONS[1]!)).toBeLessThan(
            destination.textContent!.indexOf(QUESTIONS[2]!),
        );
        expect(readExampleQuestions("org_example", "ag_ava")).toEqual({
            questions: QUESTIONS,
            notice: null,
        });
        expect(calls.filter((call) => call.method === "POST")).toHaveLength(1);
    });

    it("keeps the same example company when the API answers 200 created false", async () => {
        const user = userEvent.setup();
        const calls = installFetch((call) => {
            if (call.method === "POST") return json(200, exampleOrgBody({ created: false }));
            return json(200, AGENTS);
        });
        build();
        await user.click(exampleButton());
        const destination = await screen.findByTestId("destination");
        expect(destination.textContent).toContain("/orgs/org_example/agents/ag_ava/test-chat");
        expect(calls.filter((call) => call.method === "POST")).toHaveLength(1);
        expect(readExampleQuestions("org_example", "ag_ava")?.questions).toEqual(QUESTIONS);
    });

    it("carries the pending-index notice to the test tab", async () => {
        const user = userEvent.setup();
        installFetch((call) => {
            if (call.method === "POST") {
                return json(
                    201,
                    exampleOrgBody({ created: true, notice: "embedding model unavailable" }),
                );
            }
            return json(200, AGENTS);
        });
        build();
        await user.click(exampleButton());
        await screen.findByTestId("destination");
        expect(readExampleQuestions("org_example", "ag_ava")).toEqual({
            questions: QUESTIONS,
            notice: "embedding model unavailable",
        });
    });

    it("shows the error, does not navigate and can retry without creating a second company", async () => {
        const user = userEvent.setup();
        let attempt = 0;
        const calls = installFetch((call) => {
            if (call.method === "POST") {
                attempt += 1;
                if (attempt === 1) {
                    return json(500, { code: "internal", message: "boom", details: null });
                }
                return json(200, exampleOrgBody({ created: false }));
            }
            return json(200, AGENTS);
        });
        build();
        await user.click(exampleButton());
        expect(await screen.findByText("Could not create the example company")).toBeInTheDocument();
        expect(screen.getByText("Nothing was changed. Try again.")).toBeInTheDocument();
        expect(screen.queryByTestId("destination")).toBeNull();
        await waitFor(() => expect(exampleButton()).toBeEnabled());
        await user.click(exampleButton());
        expect(await screen.findByTestId("destination")).toBeInTheDocument();
        expect(calls.filter((call) => call.method === "POST")).toHaveLength(2);
    });

    it("prevents a double submission while the company is being created", async () => {
        const user = userEvent.setup();
        let release: (() => void) | null = null;
        const calls = installFetch((call) => {
            if (call.method === "POST") {
                return new Promise<Response>((resolve) => {
                    release = () => resolve(json(201, exampleOrgBody({ created: true })));
                });
            }
            return json(200, AGENTS);
        });
        build();
        await user.click(exampleButton());
        expect(await screen.findByText("Creating the example company…")).toBeInTheDocument();
        expect(exampleButton()).toHaveAttribute("aria-busy", "true");
        await user.click(exampleButton());
        expect(calls.filter((call) => call.method === "POST")).toHaveLength(1);
        await waitFor(() => expect(release).not.toBeNull());
        release!();
        expect(await screen.findByTestId("destination")).toBeInTheDocument();
    });

    it("explains when the example company came without an assistant", async () => {
        const user = userEvent.setup();
        installFetch((call) => {
            if (call.method === "POST") return json(201, exampleOrgBody({ created: true }));
            return json(200, { items: [], next_cursor: null });
        });
        build();
        await user.click(exampleButton());
        expect(
            await screen.findByText("The example company was created without an assistant."),
        ).toBeInTheDocument();
        expect(screen.queryByTestId("destination")).toBeNull();
    });

    it("Start from scratch calls the current flow without calling the example API", async () => {
        const user = userEvent.setup();
        const calls = installFetch(() => json(200, {}));
        const scratch = build();
        await user.click(screen.getByRole("button", { name: "Start from scratch" }));
        expect(scratch).toHaveBeenCalledTimes(1);
        expect(calls).toHaveLength(0);
    });
});
