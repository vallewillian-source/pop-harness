import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import type { Agent } from "../../api/agents";
import { clearAgentAvatarCache } from "../../api/agentAvatars";
import { setToken } from "../../api/client";
import { FakeServer } from "../../testing/server";
import { waitForModalFocus } from "../../testing/modal";
import { AgentAvatarModal } from "./AgentAvatarModal";

const ORG = "org_1";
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

function agent(overrides: Partial<Agent> = {}): Agent {
    return {
        id: "ag_1",
        org_id: ORG,
        name: "Bia Souza",
        slug: "bia",
        description: "Answers questions.",
        status: "active",
        provider: "antigravity",
        model: "model-1",
        default_department_id: null,
        human_handoff_department_id: null,
        avatar_version: null,
        avatar_border_color: null,
        version: 1,
        created_at: 1,
        updated_at: 1,
        ...overrides,
    };
}

function savedAvatarResponse() {
    return {
        status: 200,
        text: "image-bytes",
        headers: { "cache-control": "private, max-age=3600, immutable", etag: '"v1"' },
    };
}

function renderModal(current: Agent) {
    const onClose = vi.fn();
    const onSaved = vi.fn();
    const view = render(
        <AgentAvatarModal open orgId={ORG} agent={current} onClose={onClose} onSaved={onSaved} />,
    );
    return { ...view, onClose, onSaved };
}

function modalRoot(): HTMLElement {
    const root = document.querySelector(".poph-aam");
    if (root === null) throw new Error("modal root missing");
    return root as HTMLElement;
}

function heroRingVar(): string {
    return modalRoot().style.getPropertyValue("--poph-hero-ring").trim();
}

function heroImage(): HTMLImageElement | null {
    return document.querySelector(".poph-aam__hero img");
}

function miniRings(): string[] {
    return [...document.querySelectorAll(".poph-aam__minis .sofa-avatar")].map((node) =>
        (node as HTMLElement).style.getPropertyValue("--pop-screen-identity").trim(),
    );
}

function pngFile(name = "photo.png"): File {
    return new File([new Uint8Array(512)], name, { type: "image/png" });
}

function chooseFile(file: File): void {
    const input = document.querySelector('input[type="file"]') as HTMLInputElement;
    expect(input).not.toBeNull();
    fireEvent.change(input, { target: { files: [file] } });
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

describe("AgentAvatarModal", () => {
    it("opens with initials, the saved color name and a disabled save", async () => {
        renderModal(agent({ avatar_border_color: "teal" }));
        await waitForModalFocus();

        expect(screen.getByRole("dialog")).toBeInTheDocument();
        expect(heroImage()).toBeNull();
        expect(document.querySelector(".poph-aam__hero-initials")).toHaveTextContent("BS");
        expect(screen.getByRole("radio", { name: "Teal" })).toHaveAttribute("aria-checked", "true");
        expect(screen.getByRole("radio", { name: "Blue (default)" })).toHaveAttribute(
            "aria-checked",
            "false",
        );
        expect(heroRingVar()).toBe("var(--poph-agent-ring-teal)");
        expect(miniRings()).toEqual([
            "var(--poph-agent-ring-teal)",
            "var(--poph-agent-ring-teal)",
        ]);
        expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    });

    it("updates hero and context previews immediately when a swatch is picked", async () => {
        const user = userEvent.setup();
        renderModal(agent());
        await waitForModalFocus();

        await user.click(screen.getByRole("radio", { name: "Amber" }));

        expect(screen.getByRole("radio", { name: "Amber" })).toHaveAttribute(
            "aria-checked",
            "true",
        );
        expect(heroRingVar()).toBe("var(--poph-agent-ring-amber)");
        expect(miniRings()).toEqual([
            "var(--poph-agent-ring-amber)",
            "var(--poph-agent-ring-amber)",
        ]);
        expect(screen.getByRole("button", { name: "Save" })).toBeEnabled();
    });

    it("moves swatch selection with the arrow keys and wraps around", async () => {
        const user = userEvent.setup();
        renderModal(agent());
        await waitForModalFocus();

        const blue = screen.getByRole("radio", { name: "Blue (default)" });
        blue.focus();
        await user.keyboard("{ArrowRight}");
        const cyan = screen.getByRole("radio", { name: "Cyan" });
        expect(cyan).toHaveAttribute("aria-checked", "true");
        expect(document.activeElement).toBe(cyan);

        await user.keyboard("{ArrowLeft}{ArrowLeft}");
        const indigo = screen.getByRole("radio", { name: "Indigo" });
        expect(indigo).toHaveAttribute("aria-checked", "true");
        expect(document.activeElement).toBe(indigo);
        expect(heroRingVar()).toBe("var(--poph-agent-ring-indigo)");
    });

    it("shows the staged image in every preview as soon as a file is chosen", async () => {
        renderModal(agent());
        await waitForModalFocus();

        chooseFile(pngFile());

        await waitFor(() => {
            expect(heroImage()?.getAttribute("src")).toBe("blob:agent-1");
        });
        const miniImages = document.querySelectorAll(".poph-aam__minis img");
        expect([...miniImages].map((node) => node.getAttribute("src"))).toEqual([
            "blob:agent-1",
            "blob:agent-1",
        ]);
        expect(screen.getByText(/photo\.png/)).toBeInTheDocument();
        expect(screen.getByRole("button", { name: "Save" })).toBeEnabled();
    });

    it("rejects an unsupported file with an alert and keeps save disabled", async () => {
        renderModal(agent());
        await waitForModalFocus();

        chooseFile(new File([new Uint8Array(64)], "dance.gif", { type: "image/gif" }));

        expect(await screen.findByRole("alert")).toHaveTextContent(
            "Use a PNG, JPG or WebP image.",
        );
        expect(heroImage()).toBeNull();
        expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
    });

    it("saves a color-only change with PATCH and the current version", async () => {
        const updated = agent({ version: 2, avatar_border_color: "teal" });
        const server = new FakeServer()
            .respond("PATCH", "/agents/ag_1", { status: 200, body: updated })
            .install();
        const user = userEvent.setup();
        const { onSaved, onClose } = renderModal(agent());
        await waitForModalFocus();

        await user.click(screen.getByRole("radio", { name: "Teal" }));
        await user.click(screen.getByRole("button", { name: "Save" }));

        await waitFor(() => expect(onSaved).toHaveBeenCalledWith(updated));
        expect(onClose).toHaveBeenCalledTimes(1);
        const [call] = server.callsFor("PATCH", "/agents/ag_1");
        expect(call?.headers["if-match"]).toBe("1");
        expect(call?.body).toMatchObject({ avatar_border_color: "teal" });
        expect(server.callsFor("PUT", "/avatar")).toHaveLength(0);
        expect(server.callsFor("DELETE", "/avatar")).toHaveLength(0);
    });

    it("reports a version conflict without closing or losing the choice", async () => {
        new FakeServer()
            .respond("PATCH", "/agents/ag_1", {
                status: 412,
                body: { code: "version_conflict", message: "stale", details: null },
            })
            .install();
        const user = userEvent.setup();
        const { onSaved } = renderModal(agent());
        await waitForModalFocus();

        await user.click(screen.getByRole("radio", { name: "Rose" }));
        await user.click(screen.getByRole("button", { name: "Save" }));

        expect(await screen.findByRole("alert")).toHaveTextContent(
            "This assistant changed while you were editing.",
        );
        expect(onSaved).not.toHaveBeenCalled();
        expect(screen.getByRole("radio", { name: "Rose" })).toHaveAttribute(
            "aria-checked",
            "true",
        );
        expect(screen.getByRole("dialog")).toBeInTheDocument();
    });

    it("uploads a staged file with PUT and the changed border color, then revokes the preview", async () => {
        const updated = agent({ version: 2, avatar_version: "srv1", avatar_border_color: "teal" });
        const server = new FakeServer()
            .respond("PUT", "/avatar", { status: 200, body: updated })
            .install();
        const user = userEvent.setup();
        const { onSaved } = renderModal(agent());
        await waitForModalFocus();

        chooseFile(pngFile());
        await waitFor(() => expect(heroImage()?.getAttribute("src")).toBe("blob:agent-1"));
        await user.click(screen.getByRole("radio", { name: "Teal" }));
        await user.click(screen.getByRole("button", { name: "Save" }));

        await waitFor(() => expect(onSaved).toHaveBeenCalledWith(updated));
        const [call] = server.callsFor("PUT", "/avatar");
        expect(call?.url).toContain("/agents/ag_1/avatar");
        expect(call?.headers["if-match"]).toBe("1");
        const form = call?.raw as FormData;
        expect(form).toBeInstanceOf(FormData);
        expect(form.get("border_color")).toBe("teal");
        const sent = form.get("file") as File;
        expect(sent.name).toBe("photo.png");
        expect(sent.type).toBe("image/png");
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-1");
    });

    it("deletes the saved photo and then patches the color with the delete response version", async () => {
        const afterDelete = agent({ version: 2, avatar_version: null });
        const afterPatch = agent({ version: 3, avatar_version: null, avatar_border_color: "amber" });
        const server = new FakeServer()
            .respond("GET", "/avatar", savedAvatarResponse())
            .respond("DELETE", "/avatar", { status: 200, body: afterDelete })
            .respond("PATCH", "/agents/ag_1", { status: 200, body: afterPatch })
            .install();
        const user = userEvent.setup();
        const { onSaved } = renderModal(agent({ avatar_version: "v1" }));
        await waitForModalFocus();
        await waitFor(() => expect(heroImage()).not.toBeNull());

        await user.click(screen.getByRole("button", { name: "Remove" }));
        expect(heroImage()).toBeNull();
        expect(document.querySelector(".poph-aam__hero-initials")).toHaveTextContent("BS");

        await user.click(screen.getByRole("radio", { name: "Amber" }));
        await user.click(screen.getByRole("button", { name: "Save" }));

        await waitFor(() => expect(onSaved).toHaveBeenCalledWith(afterPatch));
        const writeCalls = server.calls.filter(
            (call) => call.method === "DELETE" || call.method === "PATCH",
        );
        expect(writeCalls.map((call) => call.method)).toEqual(["DELETE", "PATCH"]);
        expect(writeCalls[1]?.headers["if-match"]).toBe("2");
        expect(writeCalls[1]?.body).toMatchObject({ avatar_border_color: "amber" });
        expect(server.callsFor("PUT", "/avatar")).toHaveLength(0);
    });

    it("discards a staged file on cancel and revokes its preview url without saving", async () => {
        const server = new FakeServer().install();
        const user = userEvent.setup();
        const { onClose, onSaved } = renderModal(agent());
        await waitForModalFocus();

        chooseFile(pngFile());
        await waitFor(() => expect(heroImage()?.getAttribute("src")).toBe("blob:agent-1"));

        await user.click(screen.getByRole("button", { name: "Cancel" }));

        expect(onClose).toHaveBeenCalledTimes(1);
        expect(onSaved).not.toHaveBeenCalled();
        expect(revokeObjectURL).toHaveBeenCalledWith("blob:agent-1");
        expect(server.calls).toHaveLength(0);
    });

    it("removing a merely staged file restores initials and dirty-free save", async () => {
        renderModal(agent());
        await waitForModalFocus();

        chooseFile(pngFile());
        await waitFor(() => expect(heroImage()).not.toBeNull());

        const user = userEvent.setup();
        await user.click(screen.getByRole("button", { name: "Remove" }));

        expect(heroImage()).toBeNull();
        expect(screen.getByRole("button", { name: "Save" })).toBeDisabled();
        expect(screen.queryByRole("button", { name: "Remove" })).toBeNull();
    });
});
