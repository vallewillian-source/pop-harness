import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { ActionExecutor } from "./executor";
import { AffordanceRegistry, PauseController } from "./registry";
import type { SnapshotScreen } from "./snapshot";

const SCREEN: SnapshotScreen = { route: "agents.instructions", level: "write" };

let host: HTMLDivElement;

beforeEach(() => {
    host = document.createElement("div");
    document.body.appendChild(host);
});

afterEach(() => {
    host.remove();
    document.body.innerHTML = "";
});

function mount<T extends HTMLElement>(element: T): T {
    host.appendChild(element);
    return element;
}

function textInput(): HTMLInputElement {
    const input = document.createElement("input");
    input.type = "text";
    return mount(input);
}

describe("ActionExecutor", () => {
    it("runs every action type in order", async () => {
        const registry = new AffordanceRegistry();
        const name = textInput();
        const tone = mount(document.createElement("select"));
        tone.innerHTML =
            '<option value="casual">Casual</option><option value="formal">Formal</option>';
        tone.value = "casual";
        const handoff = mount(document.createElement("input"));
        handoff.type = "checkbox";
        const preview = mount(document.createElement("button"));
        const clicked = vi.fn();
        preview.addEventListener("click", clicked);

        registry.register({ id: "name", kind: "text", label: "Name", value: "", element: name });
        registry.register({
            id: "tone",
            kind: "select",
            label: "Tone",
            value: "casual",
            options: ["casual", "formal"],
            element: tone,
        });
        registry.register({
            id: "handoff",
            kind: "toggle",
            label: "Transfer to a human",
            value: false,
            element: handoff,
        });
        registry.register({
            id: "preview",
            kind: "button",
            label: "Preview",
            element: preview,
        });

        const navigate = vi.fn();
        const scroll = vi.fn();
        const executor = new ActionExecutor(registry, {
            screen: SCREEN,
            navigate,
            scroll,
            currentRoute: () => "agents.instructions",
        });

        const result = await executor.run([
            { type: "focus", id: "name" },
            { type: "fill", id: "name", value: "Bia" },
            { type: "select", id: "tone", value: "formal" },
            { type: "toggle", id: "handoff", value: "on" },
            { type: "click", id: "preview" },
            { type: "navigate", route: "agents" },
            { type: "scroll", direction: "down" },
            { type: "highlight", id: "name", tip: "Type the name here" },
            { type: "wait_for", screen: "agents.instructions" },
        ]);

        expect(result.outcome).toBe("ok");
        expect(result.failedAt).toBeUndefined();
        expect(name.value).toBe("Bia");
        expect(tone.value).toBe("formal");
        expect(handoff.checked).toBe(true);
        expect(clicked).toHaveBeenCalledTimes(1);
        expect(navigate).toHaveBeenCalledWith("agents");
        expect(scroll).toHaveBeenCalledWith("down");
        expect(name.getAttribute("data-assistant-tip")).toBe("Type the name here");
        expect(registry.get("tone")?.value).toBe("formal");
        expect(result.snapshotDiff).toContain('~ f name text "Name" ="Bia" (3c)');
    });

    it("animates short text and sets long text at once", async () => {
        const registry = new AffordanceRegistry();
        const short = textInput();
        const long = textInput();
        let shortEvents = 0;
        let longEvents = 0;
        short.addEventListener("input", () => {
            shortEvents += 1;
        });
        long.addEventListener("input", () => {
            longEvents += 1;
        });
        registry.register({ id: "short", kind: "text", label: "Short", value: "", element: short });
        registry.register({ id: "long", kind: "text", label: "Long", value: "", element: long });

        const executor = new ActionExecutor(registry, { screen: SCREEN });
        await executor.run([
            { type: "fill", id: "short", value: "Bia" },
            { type: "fill", id: "long", value: "x".repeat(40) },
        ]);

        expect(shortEvents).toBe(3);
        expect(longEvents).toBe(1);
    });

    it("keeps the change underline until the changes are reset", async () => {
        const registry = new AffordanceRegistry();
        const name = textInput();
        registry.register({ id: "name", kind: "text", label: "Name", value: "", element: name });

        const executor = new ActionExecutor(registry, { screen: SCREEN });
        await executor.run([{ type: "fill", id: "name", value: "Bia" }]);

        expect(name.classList.contains("poph-assistant-change")).toBe(true);
        expect(name.getAttribute("data-assistant-changed")).toBe("true");
        expect(registry.isChanged("name")).toBe(true);

        registry.resetChanges();
        expect(name.classList.contains("poph-assistant-change")).toBe(false);
        expect(name.hasAttribute("data-assistant-changed")).toBe(false);
        expect(registry.isChanged("name")).toBe(false);
    });

    it("answers unavailable for an unknown id and does not run later actions", async () => {
        const registry = new AffordanceRegistry();
        const preview = mount(document.createElement("button"));
        const clicked = vi.fn();
        preview.addEventListener("click", clicked);
        registry.register({ id: "preview", kind: "button", label: "Preview", element: preview });

        const executor = new ActionExecutor(registry, { screen: SCREEN });
        const result = await executor.run([
            { type: "focus", id: "missing" },
            { type: "click", id: "preview" },
        ]);

        expect(result.outcome).toBe("unavailable");
        expect(result.failedAt).toBe(0);
        expect(clicked).not.toHaveBeenCalled();
        expect(result.snapshotDiff).toBe("");
    });

    it("answers stale when the element disappeared after the portrait", async () => {
        const registry = new AffordanceRegistry();
        const preview = document.createElement("button");
        host.appendChild(preview);
        registry.register({ id: "preview", kind: "button", label: "Preview", element: preview });
        preview.remove();

        const executor = new ActionExecutor(registry, { screen: SCREEN });
        const result = await executor.run([{ type: "click", id: "preview" }]);

        expect(result.outcome).toBe("stale");
        expect(result.failedAt).toBe(0);
    });

    it("intercepts a commit click and returns a tray candidate", async () => {
        const registry = new AffordanceRegistry();
        const name = textInput();
        const onCommit = vi.fn();
        registry.register({ id: "name", kind: "text", label: "Name", value: "Old", element: name });
        registry.register({
            id: "save",
            kind: "commit",
            label: "Save instructions",
            commit: { risk: "R2", destructive: false, onCommit },
        });

        const executor = new ActionExecutor(registry, { screen: SCREEN });
        const result = await executor.run([
            { type: "fill", id: "name", value: "New" },
            { type: "click", id: "save" },
        ]);

        expect(result.outcome).toBe("ok");
        expect(onCommit).not.toHaveBeenCalled();
        expect(result.trayCandidate).toMatchObject({
            affordanceId: "save",
            summary: "Save instructions",
            risk: "R2",
            destructive: false,
        });
        expect(result.trayCandidate?.diff).toContain('~ f name text "Name" ="New" (3c)');
    });

    it("stops with paused and returns focus when the person takes over", async () => {
        const pause = new PauseController();
        const registry = new AffordanceRegistry();
        const name = textInput();
        const target = textInput();
        const later = mount(document.createElement("button"));
        const laterClick = vi.fn();
        later.addEventListener("click", laterClick);

        target.addEventListener("input", () => {
            pause.pause();
            name.focus();
        });

        registry.register({ id: "name", kind: "text", label: "Name", value: "", element: name });
        registry.register({
            id: "target",
            kind: "text",
            label: "Target",
            value: "",
            element: target,
        });
        registry.register({ id: "later", kind: "button", label: "Later", element: later });

        const executor = new ActionExecutor(registry, { screen: SCREEN, pause });
        const result = await executor.run([
            { type: "focus", id: "target" },
            { type: "fill", id: "target", value: "abc" },
            { type: "click", id: "later" },
        ]);

        expect(result.outcome).toBe("paused");
        expect(result.failedAt).toBe(2);
        expect(laterClick).not.toHaveBeenCalled();
        expect(document.activeElement).toBe(target);
    });

    it("refuses navigation the level does not allow", async () => {
        const registry = new AffordanceRegistry();
        const navigate = vi.fn();
        const executor = new ActionExecutor(registry, {
            screen: { ...SCREEN, level: "read" },
            navigate,
        });

        const result = await executor.run([{ type: "navigate", route: "agents" }]);

        expect(result.outcome).toBe("refused");
        expect(navigate).not.toHaveBeenCalled();
    });

    it("uses the catalogue tip when highlight carries no text", async () => {
        const registry = new AffordanceRegistry();
        const name = textInput();
        registry.register({ id: "name", kind: "text", label: "Name", value: "", element: name });

        const executor = new ActionExecutor(registry, { screen: SCREEN });
        await executor.run([{ type: "highlight", id: "name" }]);

        expect(name.getAttribute("data-assistant-tip")).toBe("The assistant is acting here");
    });
});
