import { mascotLab } from "../../i18n/pt-BR/mascotLab";
import type { MascotState } from "../clip";

export type Line = { from: "user" | "bot" | "note"; text: string };

export type Cue = {
    at: number;
    state?: MascotState;
    line?: Line;
    stream?: { text: string; over: number };
    tray?: boolean;
};

const SCRIPT = mascotLab.script;

export const CONVERSATION: readonly Cue[] = [
    { at: 0, state: "idle" },
    { at: 3200, line: { from: "user", text: SCRIPT.question }, state: "thinking" },
    { at: 8200, state: "searching", line: { from: "note", text: SCRIPT.looking } },
    { at: 13600, state: "reading", line: { from: "note", text: SCRIPT.reading } },
    { at: 18800, state: "writing", line: { from: "bot", text: "" }, stream: { text: SCRIPT.answer, over: 7600 } },
    { at: 26600, state: "done" },
    { at: 32600, line: { from: "user", text: SCRIPT.request }, state: "thinking" },
    { at: 37200, state: "writing" },
    { at: 37420, state: "searching" },
    { at: 37700, state: "thinking" },
    { at: 38100, state: "approval", line: { from: "bot", text: SCRIPT.ready }, tray: true },
    { at: 46800, state: "done", tray: false, line: { from: "note", text: SCRIPT.applied } },
    { at: 52600, line: { from: "user", text: SCRIPT.report }, state: "thinking" },
    { at: 57200, state: "error", line: { from: "note", text: SCRIPT.failed } },
    { at: 64000, state: "idle" },
];

export const CONVERSATION_MS = 67000;
