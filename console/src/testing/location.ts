import { vi } from "vitest";

export type StubbedLocation = {
    readonly origin: string;
    readonly pathname: string;
    readonly search: string;
    readonly hash: string;
    readonly href: string;
    assign: ReturnType<typeof vi.fn>;
};

export function stubLocation(address: string): StubbedLocation {
    let current = new URL(address);
    const move = (next: string): void => {
        current = new URL(next, current.origin);
    };
    const location = {
        get origin() {
            return current.origin;
        },
        get pathname() {
            return current.pathname;
        },
        get search() {
            return current.search;
        },
        get hash() {
            return current.hash;
        },
        get href() {
            return current.href;
        },
        assign: vi.fn(move),
        replace: vi.fn(move),
    };
    const replaceState = window.history.replaceState.bind(window.history);
    vi.spyOn(window.history, "replaceState").mockImplementation((state, _title, url) => {
        if (typeof url === "string") move(url);
        replaceState(state, "", url);
    });
    vi.stubGlobal("location", location);
    return location;
}
