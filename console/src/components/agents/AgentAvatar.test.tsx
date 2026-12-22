import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { act, render, screen, waitFor } from "@testing-library/react";
import { clearAgentAvatarCache, invalidateAgentAvatar } from "../../api/agentAvatars";
import { setToken } from "../../api/client";
import { FakeServer } from "../../testing/server";
import { AgentAvatar } from "./AgentAvatar";

const createObjectURL = vi.fn();
const revokeObjectURL = vi.fn();
let objectUrlSequence = 0;

function installObjectUrls(): void {
    objectUrlSequence = 0;
    createObjectURL.mockReset();
    createObjectURL.mockImplementation(() => `blob:agent-${++objectUrlSequence}`);
    revokeObjectURL.mockReset();
    Object.defineProperty(URL, "createObjectURL", {
        configurable: true,
        writable: true,
        value: createObjectURL,
    });
    Object.defineProperty(URL, "revokeObjectURL", {
        configurable: true,
        writable: true,
        value: revokeObjectURL,
    });
}

beforeEach(() => {
    installObjectUrls();
    clearAgentAvatarCache();
    setToken("poph_test_token");
});

afterEach(() => {
    clearAgentAvatarCache();
    setToken(null);
    vi.unstubAllGlobals();
});

function ringOf(container: HTMLElement): string {
    const avatar = container.querySelector(".sofa-avatar") as HTMLElement;
    return avatar.style.getPropertyValue("--pop-screen-identity").trim();
}

describe("AgentAvatar", () => {
    it("falls back to initials with the default blue ring and no fetch without a version", () => {
        const server = new FakeServer().install();
        const view = render(<AgentAvatar name="Bia Souza" />);

        expect(screen.getByText("BS")).toBeInTheDocument();
        expect(view.container.querySelector("img")).toBeNull();
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-blue)");
        expect(server.calls).toHaveLength(0);
    });

    it("renders an explicit src image with the chosen ring token", () => {
        const view = render(
            <AgentAvatar name="Bia Souza" src="blob:staged-1" borderColor="teal" size={32} />,
        );

        const image = view.container.querySelector("img") as HTMLImageElement;
        expect(image).not.toBeNull();
        expect(image.getAttribute("src")).toBe("blob:staged-1");
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-teal)");
    });

    it("normalizes unknown and empty colors to the blue token", () => {
        const unknown = render(<AgentAvatar name="Bia" borderColor="purple" />);
        expect(ringOf(unknown.container)).toBe("var(--poph-agent-ring-blue)");
        unknown.unmount();

        const empty = render(<AgentAvatar name="Bia" borderColor="" />);
        expect(ringOf(empty.container)).toBe("var(--poph-agent-ring-blue)");
    });

    it("resets the failed image state when the source changes", () => {
        const view = render(<AgentAvatar name="Bia Souza" src={null} />);
        expect(view.container.querySelector("img")).toBeNull();
        expect(screen.getByText("BS")).toBeInTheDocument();

        view.rerender(<AgentAvatar name="Bia Souza" src="blob:next-1" />);
        const image = view.container.querySelector("img") as HTMLImageElement;
        expect(image.getAttribute("src")).toBe("blob:next-1");

        view.rerender(<AgentAvatar name="Bia Souza" src={null} />);
        expect(view.container.querySelector("img")).toBeNull();
        expect(screen.getByText("BS")).toBeInTheDocument();
    });

    it("loads the saved avatar through the authenticated cache by version", async () => {
        const server = new FakeServer()
            .respond("GET", "/avatar", {
                status: 200,
                text: "image-bytes",
                headers: { "cache-control": "private, max-age=3600, immutable", etag: '"v1"' },
            })
            .install();
        const view = render(
            <AgentAvatar
                name="Bia Souza"
                orgId="org_1"
                agentId="ag_1"
                avatarVersion="v1"
                borderColor="amber"
            />,
        );

        await waitFor(() => {
            expect(view.container.querySelector("img")).not.toBeNull();
        });
        const found = view.container.querySelector("img") as HTMLImageElement;
        expect(found.getAttribute("src")).toBe("blob:agent-1");
        expect(ringOf(view.container)).toBe("var(--poph-agent-ring-amber)");
        expect(server.callsFor("GET", "/avatar")).toHaveLength(1);
        expect(server.callsFor("GET", "/avatar")[0]?.url).toContain("/agents/ag_1/avatar?v=v1");
    });

    it("reloads the photo when the avatar is invalidated while it is loading", async () => {
        const pending: Array<(response: Response) => void> = [];
        vi.stubGlobal(
            "fetch",
            vi.fn(
                () =>
                    new Promise<Response>((resolve) => {
                        pending.push(resolve);
                    }),
            ),
        );
        const view = render(
            <AgentAvatar
                name="Bia Souza"
                orgId="org_1"
                agentId="ag_1"
                avatarVersion="v1"
                borderColor="amber"
            />,
        );
        await waitFor(() => expect(pending).toHaveLength(1));

        act(() => {
            invalidateAgentAvatar("org_1", "ag_1");
        });
        await waitFor(() => expect(pending).toHaveLength(2));

        const answer = (text: string) =>
            ({
                status: 200,
                ok: true,
                headers: new Headers({
                    "cache-control": "private, max-age=3600, immutable",
                    etag: `"${text}"`,
                }),
                text: async () => text,
                json: async () => JSON.parse(text),
                blob: async () => new Blob([text]),
                arrayBuffer: async () => new TextEncoder().encode(text).buffer,
            }) as unknown as Response;

        pending[1]?.(answer("new"));
        await waitFor(() => {
            expect(view.container.querySelector("img")).not.toBeNull();
        });
        expect(view.container.querySelector("img")?.getAttribute("src")).toBe("blob:agent-1");

        pending[0]?.(answer("old"));
        await waitFor(() => expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-2"));
        expect(view.container.querySelector("img")?.getAttribute("src")).toBe("blob:agent-1");
    });
});
