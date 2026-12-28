import type { MascotState } from "../clip";

export type Line = { from: "user" | "bot" | "note"; text: string };

export type Cue = {
    at: number;
    state?: MascotState;
    line?: Line;
    stream?: { text: string; over: number };
    tray?: boolean;
};

const ANSWER =
    "Forty-two conversations came in today. Nine are still waiting for a person, and three of those have been open for more than two hours. The busiest hour was 10 to 11 in the morning.";

export const CONVERSATION: readonly Cue[] = [
    { at: 0, state: "idle" },
    { at: 3200, line: { from: "user", text: "How many conversations came in today?" }, state: "thinking" },
    { at: 8200, state: "searching", line: { from: "note", text: "Looking through the Inbox" } },
    { at: 13600, state: "reading", line: { from: "note", text: "Reading 42 conversations" } },
    { at: 18800, state: "writing", line: { from: "bot", text: "" }, stream: { text: ANSWER, over: 7600 } },
    { at: 26600, state: "done" },
    { at: 32600, line: { from: "user", text: "Assign the three oldest to Marina." }, state: "thinking" },
    { at: 37200, state: "writing" },
    { at: 37420, state: "searching" },
    { at: 37700, state: "thinking" },
    { at: 38100, state: "approval", line: { from: "bot", text: "Ready. Review the change before I apply it." }, tray: true },
    { at: 46800, state: "done", tray: false, line: { from: "note", text: "Applied: 3 conversations assigned" } },
    { at: 52600, line: { from: "user", text: "Now send the report by e-mail." }, state: "thinking" },
    { at: 57200, state: "error", line: { from: "note", text: "The e-mail channel did not answer." } },
    { at: 64000, state: "idle" },
];

export const CONVERSATION_MS = 67000;
