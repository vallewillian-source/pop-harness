import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import type { AssistantToolEvent } from "../../api/assistant";
import { SWAP_HOLD_MS } from "../../mascot/director";
import { routeIdForPath } from "./AssistantPanel";
import {
    ACTIVITY_MS,
    ERASED_MS,
    LONG_DRAFT,
    SPREE,
    TOOL_GAP_MS,
    TOOL_LIMIT_MS,
    TOOL_MS,
    TOOL_RUN_MS,
    TYPING_MS,
    WRITING_MS,
    mascotLabelFor,
    mascotStateFor,
    mascotTopicFor,
    useAssistantMascot,
    type AssistantMascotInput,
    type AssistantSignals,
} from "./mascotSignals";

const QUIET: AssistantSignals = {
    offline: false,
    disabled: false,
    streaming: false,
    writing: false,
    activity: null,
    searching: false,
    busy: false,
    awaitingApproval: false,
    typing: false,
};

const INPUT: AssistantMascotInput = {
    disabled: false,
    streaming: false,
    busy: false,
    awaitingApproval: false,
    draft: "",
    routeId: "home",
};

describe("mascotStateFor", () => {
    it.each([
        [{}, "idle"],
        [{ typing: true }, "listening"],
        [{ typing: true, awaitingApproval: true }, "listening"],
        [{ awaitingApproval: true }, "approval"],
        [{ streaming: true }, "thinking"],
        [{ streaming: true, awaitingApproval: true }, "thinking"],
        [{ streaming: true, writing: true }, "writing"],
        [{ streaming: true, activity: "reading" }, "reading"],
        [{ streaming: true, writing: true, activity: "using" }, "using"],
        [{ busy: true }, "using"],
        [{ disabled: true }, "asleep"],
        [{ offline: true, streaming: true }, "offline"],
    ] as const)("%o shows %s", (change, state) => {
        expect(mascotStateFor({ ...QUIET, ...change })).toBe(state);
    });

    it("lets arriving text and screen actions show over a search", () => {
        const searching = { ...QUIET, streaming: true, searching: true };
        expect(mascotStateFor(searching)).toBe("searching");
        expect(mascotStateFor({ ...searching, writing: true })).toBe("writing");
        expect(mascotStateFor({ ...searching, activity: "using" })).toBe("using");
        expect(mascotStateFor({ ...searching, busy: true })).toBe("using");
        expect(mascotStateFor({ ...searching, streaming: false, awaitingApproval: true })).toBe("approval");
    });

    it("never claims a search unless a tool was named", () => {
        for (const streaming of [true, false]) {
            for (const writing of [true, false]) {
                expect(mascotStateFor({ ...QUIET, streaming, writing })).not.toBe("searching");
            }
        }
        expect(mascotStateFor({ ...QUIET, streaming: true, searching: true })).toBe("searching");
    });
});

describe("mascotTopicFor", () => {
    it.each([
        ["/orgs/a/agents/b", "settings"],
        ["/orgs/a/knowledge", "knowledge"],
        ["/orgs/a/channels", "channel"],
        ["/orgs/a/flows/f", "flow"],
        ["/orgs/a/operacao", "numbers"],
        ["/orgs/a/inbox/c", null],
        ["/", null],
    ])("%s gives %s", (path, topic) => {
        expect(mascotTopicFor(routeIdForPath(path))).toBe(topic);
    });

    it("knows the flow editor route", () => {
        expect(mascotTopicFor("flows.editor")).toBe("flow");
    });
});

describe("useAssistantMascot", () => {
    beforeEach(() => {
        vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout", "performance"] });
    });
    afterEach(() => {
        vi.useRealTimers();
        vi.restoreAllMocks();
    });

    const setup = (first: Partial<AssistantMascotInput> = {}) =>
        renderHook((change: Partial<AssistantMascotInput>) => useAssistantMascot({ ...INPUT, ...change }), {
            initialProps: first,
        });
    const pass = (ms: number) => act(() => void vi.advanceTimersByTime(ms));

    it("listens while the draft changes and rests a moment after", () => {
        const { result, rerender } = setup();
        rerender({ draft: "o" });
        expect(result.current.state).toBe("listening");
        pass(TYPING_MS - 200);
        rerender({ draft: "oi" });
        pass(TYPING_MS - 200);
        expect(result.current.state).toBe("listening");
        pass(400);
        expect(result.current.state).toBe("idle");
    });

    it("writes only while text arrives and goes back to thinking when it stalls", () => {
        const { result, rerender } = setup({ streaming: true });
        expect(result.current.state).toBe("thinking");
        for (let index = 0; index < 40; index += 1) {
            act(() => result.current.wrote());
            pass(100);
            expect(result.current.state).toBe("writing");
        }
        pass(WRITING_MS);
        expect(result.current.state).toBe("thinking");
        act(() => result.current.wrote());
        rerender({ streaming: false });
        expect(result.current.state).toBe("idle");
    });

    it("does not render again for every piece of text", () => {
        let renders = 0;
        const { result } = renderHook(() => {
            renders += 1;
            return useAssistantMascot({ ...INPUT, streaming: true });
        });
        act(() => result.current.wrote());
        const before = renders;
        for (let index = 0; index < 200; index += 1) {
            act(() => result.current.wrote());
            pass(5);
        }
        expect(renders).toBe(before);
    });

    it("keeps a quick screen action visible for a while", () => {
        const { result } = setup({ streaming: true });
        act(() => result.current.acted("using"));
        expect(result.current.state).toBe("using");
        pass(ACTIVITY_MS + 50);
        expect(result.current.state).toBe("thinking");
    });

    it("numbers the moments so that the same one can happen twice", () => {
        const { result } = setup();
        act(() => result.current.react("done"));
        const first = result.current.moment;
        act(() => result.current.react("done"));
        expect(result.current.moment?.state).toBe("done");
        expect(result.current.moment?.id).not.toBe(first?.id);
    });

    it("follows the browser when the network drops and returns", () => {
        const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(true);
        const { result } = setup();
        expect(result.current.state).toBe("idle");
        online.mockReturnValue(false);
        act(() => void window.dispatchEvent(new Event("offline")));
        expect(result.current.state).toBe("offline");
        online.mockReturnValue(true);
        act(() => void window.dispatchEvent(new Event("online")));
        expect(result.current.state).toBe("idle");
        expect(result.current.moment?.state).toBe("online");
    });

    it("tells an erased draft from a sent one", () => {
        const erased = setup({ draft: "a question I will drop" });
        erased.rerender({ draft: "" });
        expect(erased.result.current.moment).toBeNull();
        pass(ERASED_MS + 10);
        expect(erased.result.current.moment?.state).toBe("erased");
        const sent = setup({ draft: "a question I will send" });
        sent.rerender({ draft: "", streaming: true });
        pass(ERASED_MS + 10);
        expect(sent.result.current.moment).toBeNull();
        const short = setup({ draft: "oi" });
        short.rerender({ draft: "" });
        pass(ERASED_MS + 10);
        expect(short.result.current.moment).toBeNull();
    });

    it("marks a long draft and a risky approval", () => {
        const { result, rerender } = setup({ draft: "a" });
        expect(result.current.cues).toEqual([]);
        rerender({ draft: "a".repeat(LONG_DRAFT), risky: true });
        expect(result.current.cues).toEqual(["long", "risk"]);
    });

    it("celebrates a spree once and starts counting again", () => {
        const { result } = setup();
        act(() => result.current.react("done", SPREE - 1));
        expect(result.current.moment?.cue).toBeUndefined();
        act(() => result.current.react("done", 1));
        expect(result.current.moment?.cue).toBe("spree");
        act(() => result.current.react("done", 1));
        expect(result.current.moment?.cue).toBeUndefined();
    });

    describe("tools", () => {
        const start = (id: string, tool = "query") => ({ type: "tool.start", id, tool }) as const;
        const end = (id: string, state = "ok", tool = "query") => ({ type: "tool.end", id, tool, state }) as const;
        const answer = () => {
            const view = setup({ streaming: true });
            return {
                ...view,
                send: (...events: AssistantToolEvent[]) => act(() => events.forEach((event) => view.result.current.tool(event))),
                state: () => view.result.current.state,
            };
        };

        it.each([
            ["query", "searching"],
            ["knowledge", "searching"],
            ["products", "searching"],
            ["cart", "thinking"],
            ["files", "thinking"],
            ["flow", "thinking"],
            ["transfer", "thinking"],
            ["http", "thinking"],
            ["other", "thinking"],
            ["a-category-from-the-future", "thinking"],
            ["", "thinking"],
        ])("%s shows %s", (tool, state) => {
            const { send, state: shown } = answer();
            send(start("tool-1", tool));
            expect(shown()).toBe(state);
        });

        it("lasts while the tool runs and leaves soon after its own end", () => {
            const { send, state } = answer();
            send(start("tool-1"));
            pass(TOOL_MS * 4);
            expect(state()).toBe("searching");
            send(end("tool-9"));
            pass(TOOL_MS * 4);
            expect(state()).toBe("searching");
            send(end("tool-1"));
            pass(TOOL_GAP_MS + 10);
            expect(state()).toBe("thinking");
        });

        it("keeps a tool of milliseconds on screen long enough to be read", () => {
            const { send, state } = answer();
            send(start("tool-1"), end("tool-1"));
            pass(TOOL_MS - 20);
            expect(state()).toBe("searching");
            pass(40);
            expect(state()).toBe("thinking");
            expect(TOOL_MS - SWAP_HOLD_MS).toBeGreaterThan(1500);
        });

        it("shows a chain of short tools as one search with at most one break", () => {
            const { send, state } = answer();
            const seen: string[] = [];
            for (let index = 1; index <= 6; index += 1) {
                send(start(`tool-${index}`), end(`tool-${index}`));
                for (let step = 0; step < 32; step += 1) {
                    if (seen[seen.length - 1] !== state()) seen.push(state());
                    pass(100);
                }
            }
            expect(seen).toEqual(["searching", "thinking", "searching"]);
            pass(TOOL_RUN_MS);
            expect(state()).toBe("thinking");
        });

        it("does not blink between tools of the same batch", () => {
            const { send, state } = answer();
            send(start("tool-1"));
            pass(TOOL_MS + 1000);
            send(end("tool-1"));
            pass(20);
            expect(state()).toBe("searching");
            send(start("tool-2", "cart"), end("tool-2", "ok", "cart"), start("tool-3", "products"));
            expect(state()).toBe("searching");
        });

        it.each(["failed", "timeout", "cancelled"])("does not treat a tool that ends as %s as an error of the answer", (outcome) => {
            const { send, state, result } = answer();
            send(start("tool-1"));
            pass(TOOL_MS);
            send(end("tool-1", outcome));
            expect(result.current.moment).toBeNull();
            pass(TOOL_GAP_MS + 10);
            expect(state()).toBe("thinking");
            expect(result.current.moment).toBeNull();
        });

        it("gives way at once to text, screen actions and reactions", () => {
            const text = answer();
            text.send(start("tool-1"), end("tool-1"));
            act(() => text.result.current.wrote());
            expect(text.state()).toBe("writing");
            pass(WRITING_MS + 10);
            expect(text.state()).toBe("thinking");
            const screenAction = answer();
            screenAction.send(start("tool-1"), end("tool-1"));
            act(() => screenAction.result.current.acted("reading"));
            expect(screenAction.state()).toBe("reading");
            const trouble = answer();
            trouble.send(start("tool-1"), end("tool-1"));
            act(() => trouble.result.current.react("error"));
            expect(trouble.state()).toBe("thinking");
            expect(trouble.result.current.moment?.state).toBe("error");
        });

        it("takes over from text that already stopped", () => {
            const { send, state, result } = answer();
            act(() => result.current.wrote());
            expect(state()).toBe("writing");
            send(start("tool-1"));
            expect(state()).toBe("searching");
        });

        it("forgets an open tool when the answer ends and does not bring it to the next one", () => {
            const { send, state, rerender } = answer();
            send(start("tool-1"));
            rerender({ streaming: false, awaitingApproval: true });
            expect(state()).toBe("approval");
            rerender({ streaming: true });
            expect(state()).toBe("thinking");
        });

        it("forgets an open tool when asked and when the network drops", () => {
            const { send, state, result } = answer();
            send(start("tool-1"));
            act(() => result.current.clearTools());
            expect(state()).toBe("thinking");
            const online = vi.spyOn(navigator, "onLine", "get").mockReturnValue(false);
            send(start("tool-2"));
            act(() => void window.dispatchEvent(new Event("offline")));
            expect(state()).toBe("offline");
            online.mockReturnValue(true);
            act(() => void window.dispatchEvent(new Event("online")));
            expect(state()).toBe("thinking");
        });

        it("gives up on a tool that never ends", () => {
            const { send, state } = answer();
            send(start("tool-1"));
            pass(TOOL_LIMIT_MS + 10);
            expect(state()).toBe("thinking");
        });
    });
});

describe("mascotLabelFor", () => {
    it("names the states of work and stays silent at rest", () => {
        expect(mascotLabelFor("thinking")).toBe("assistant.mascotThinking");
        expect(mascotLabelFor("idle")).toBeNull();
        expect(mascotLabelFor("done")).toBeNull();
    });
});
