import { act, renderHook } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { routeIdForPath } from "./AssistantPanel";
import {
    ACTIVITY_MS,
    ERASED_MS,
    LONG_DRAFT,
    SPREE,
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

    it("enters the search only through the tool entry point", () => {
        const { result, rerender } = setup({ streaming: true });
        expect(result.current.state).toBe("thinking");
        rerender({ streaming: true, tool: "knowledge.search" });
        expect(result.current.state).toBe("searching");
    });
});

describe("mascotLabelFor", () => {
    it("names the states of work and stays silent at rest", () => {
        expect(mascotLabelFor("thinking")).toBe("assistant.mascotThinking");
        expect(mascotLabelFor("idle")).toBeNull();
        expect(mascotLabelFor("done")).toBeNull();
    });
});
