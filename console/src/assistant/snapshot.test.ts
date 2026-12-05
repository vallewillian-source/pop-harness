import { describe, expect, it } from "vitest";
import { AffordanceRegistry } from "./registry";
import {
    assertTokenBudget,
    diffSnapshots,
    estimateTokens,
    serializeFor,
    snapshotFor,
    type SnapshotScreen,
} from "./snapshot";

const SCREEN: SnapshotScreen = {
    route: "agents.instructions",
    scope: "agent:bia",
    level: "write",
};

const GREETING = "Hello! I am Bia, the assistant for the plans team, and I can answer now.";

const PORTRAIT = [
    '@screen agents.instructions scope="agent:bia" (lvl write)',
    'f name text "Name" ="Bia Attendant" (13c)',
    'f tone select "Tone" =casual [formal|casual|technical]',
    `f greeting text "Greeting" ="${GREETING.slice(0, 60)}" (72c)`,
    'f handoff toggle "Transfer to a human" =off',
    't instructions tab "Instructions" [active]',
    't advanced tab "Advanced"',
    'b preview button "Preview"',
    'l tools list 8 "Enabled tools": knowledge search, product search, send file, transfer, cart add +3 more',
    'c save commit "Save instructions" risk=R1',
    'c archive commit "Archive assistant" risk=R3 destructive',
    "nav inbox agents knowledge channels team products company help",
].join("\n");

function fixture(): AffordanceRegistry {
    const registry = new AffordanceRegistry();
    registry.register({ id: "name", kind: "text", label: "Name", value: "Bia Attendant" });
    registry.register({
        id: "tone",
        kind: "select",
        label: "Tone",
        value: "casual",
        options: ["formal", "casual", "technical"],
    });
    registry.register({ id: "greeting", kind: "text", label: "Greeting", value: GREETING });
    registry.register({
        id: "handoff",
        kind: "toggle",
        label: "Transfer to a human",
        value: false,
    });
    registry.register({
        id: "instructions",
        kind: "tab",
        label: "Instructions",
        active: true,
    });
    registry.register({ id: "advanced", kind: "tab", label: "Advanced" });
    registry.register({ id: "preview", kind: "button", label: "Preview" });
    registry.register({
        id: "tools",
        kind: "list",
        label: "Enabled tools",
        total: 8,
        items: [
            "knowledge search",
            "product search",
            "send file",
            "transfer",
            "cart add",
            "schedule",
            "handoff",
            "archive",
        ],
    });
    registry.register({
        id: "save",
        kind: "commit",
        label: "Save instructions",
        commit: { risk: "R1", destructive: false },
    });
    registry.register({
        id: "archive",
        kind: "commit",
        label: "Archive assistant",
        commit: { risk: "R3", destructive: true },
    });
    return registry;
}

describe("snapshotFor", () => {
    it("renders the worked portrait of the contract in order", () => {
        expect(snapshotFor(SCREEN, fixture())).toBe(PORTRAIT);
    });

    it("estimates the worked portrait at 179 tokens", () => {
        expect(estimateTokens(PORTRAIT)).toBe(179);
    });

    it("serializes the portrait with its token count", () => {
        const serialized = serializeFor(SCREEN, fixture());
        expect(serialized.snapshot).toBe(PORTRAIT);
        expect(serialized.tokens).toBe(179);
    });

    it("sends only visible and enabled affordances", () => {
        const registry = fixture();
        registry.register({
            id: "hidden",
            kind: "button",
            label: "Hidden",
            visible: false,
        });
        registry.register({
            id: "disabled",
            kind: "button",
            label: "Disabled",
            enabled: false,
        });

        const snapshot = snapshotFor(SCREEN, registry);
        expect(snapshot).not.toContain("hidden");
        expect(snapshot).not.toContain('b disabled button "Disabled"');
    });

    it("always lists a commit, marking a clean one disabled and a dirty one dirty", () => {
        const registry = new AffordanceRegistry();
        registry.register({
            id: "save",
            kind: "commit",
            label: "Save instructions",
            dirty: false,
            enabled: false,
            commit: { risk: "R1", destructive: false },
        });

        const clean = snapshotFor(SCREEN, registry);
        expect(clean).toContain('c save commit "Save instructions" risk=R1 (disabled)');

        registry.update("save", { dirty: true, enabled: true });
        const dirty = snapshotFor(SCREEN, registry);
        expect(dirty).toContain('c save commit "Save instructions" risk=R1 (dirty)');
        expect(dirty).not.toContain('c save commit "Save instructions" risk=R1 (disabled)');
    });

    it("lists only the routes the level allows", () => {
        expect(snapshotFor({ ...SCREEN, level: "read" }, fixture())).toContain(
            "\nnav inbox help",
        );
        expect(snapshotFor({ ...SCREEN, level: "write" }, fixture())).toContain(
            "\nnav inbox agents knowledge channels team products company help",
        );
        expect(snapshotFor({ ...SCREEN, level: "admin" }, fixture())).toContain(
            "\nnav inbox agents knowledge channels team products company help",
        );
    });

    it("truncates text to sixty characters and keeps the full count", () => {
        const registry = new AffordanceRegistry();
        registry.register({ id: "greeting", kind: "text", label: "Greeting", value: GREETING });

        const line = snapshotFor(SCREEN, registry).split("\n")[1]!;
        expect(line).toBe(`f greeting text "Greeting" ="${GREETING.slice(0, 60)}" (72c)`);
    });

    it("shows the first five list items, each cut to forty characters, plus the remainder", () => {
        const registry = new AffordanceRegistry();
        registry.register({
            id: "tools",
            kind: "list",
            label: "Tools",
            total: 10,
            items: [
                "a".repeat(50),
                "b",
                "c",
                "d",
                "e",
                "f",
                "g",
            ],
        });

        const line = snapshotFor(SCREEN, registry).split("\n")[1]!;
        expect(line).toBe(
            `l tools list 10 "Tools": ${"a".repeat(40)}, b, c, d, e +5 more`,
        );
    });

    it("keeps the fixture under 800 tokens and a full list screen under 2,000", () => {
        const fixtureSnapshot = snapshotFor(SCREEN, fixture());
        expect(estimateTokens(fixtureSnapshot)).toBeLessThanOrEqual(800);
        assertTokenBudget(fixtureSnapshot, 800);

        const registry = new AffordanceRegistry();
        for (let index = 0; index < 40; index += 1) {
            registry.register({
                id: `list-${index}`,
                kind: "list",
                label: `List ${index}`,
                total: 40,
                items: ["alpha", "bravo", "charlie", "delta", "echo"],
            });
        }
        const listSnapshot = snapshotFor(SCREEN, registry);
        expect(estimateTokens(listSnapshot)).toBeLessThanOrEqual(2_000);
        assertTokenBudget(listSnapshot, 2_000);
    });

    it("fails the budget when the portrait is above the ceiling", () => {
        const registry = new AffordanceRegistry();
        for (let index = 0; index < 120; index += 1) {
            registry.register({
                id: `field-${index}`,
                kind: "text",
                label: `Field ${index}`,
                value: "a value that is long enough to spend tokens",
            });
        }

        const snapshot = snapshotFor(SCREEN, registry);
        expect(estimateTokens(snapshot)).toBeGreaterThan(800);
        expect(() => assertTokenBudget(snapshot, 800)).toThrow(/budget is 800/);
    });
});

describe("diffSnapshots", () => {
    function before(): AffordanceRegistry {
        const registry = new AffordanceRegistry();
        registry.register({
            id: "tone",
            kind: "select",
            label: "Tone",
            value: "casual",
            options: ["formal", "casual", "technical"],
        });
        registry.register({ id: "advanced", kind: "tab", label: "Advanced" });
        registry.register({ id: "preview", kind: "button", label: "Preview" });
        registry.register({
            id: "save",
            kind: "commit",
            label: "Save instructions",
            commit: { risk: "R1", destructive: false },
        });
        return registry;
    }

    function after(): AffordanceRegistry {
        const registry = new AffordanceRegistry();
        registry.register({
            id: "tone",
            kind: "select",
            label: "Tone",
            value: "formal",
            options: ["formal", "casual", "technical"],
        });
        registry.register({ id: "advanced", kind: "tab", label: "Advanced", active: true });
        registry.register({ id: "company", kind: "text", label: "Company", value: "Acme" });
        registry.register({
            id: "save",
            kind: "commit",
            label: "Save instructions",
            dirty: true,
            commit: { risk: "R1", destructive: false },
        });
        return registry;
    }

    it("returns the changed, added and removed lines in the portrait grammar", () => {
        expect(
            diffSnapshots(snapshotFor(SCREEN, before()), snapshotFor(SCREEN, after())),
        ).toBe(
            [
                '~ f tone select "Tone" =formal [formal|casual|technical]',
                '~ t advanced tab "Advanced" [active]',
                '+ f company text "Company" ="Acme" (4c)',
                '- b preview button "Preview"',
                '~ c save commit "Save instructions" risk=R1 (dirty)',
            ].join("\n"),
        );
    });

    it("returns an empty string when nothing changed", () => {
        const snapshot = snapshotFor(SCREEN, before());
        expect(diffSnapshots(snapshot, snapshot)).toBe("");
    });
});
