import type { ReactNode } from "react";
import { act, renderHook, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { listOrgPeople, personNameFallback } from "../api/people";
import {
    createExtensionRegistry,
    ExtensionProvider,
    type ExtensionRegistry,
    type Person,
} from "../extensions/registry";
import { FakeServer } from "../testing/server";
import { clearPeopleCache, usePeople } from "./usePeople";

vi.mock("../ui/UiConfigProvider", () => ({
    useUiConfig: () => ({
        pop_auth: true,
        auth_mode: "external",
        token_param: "token",
        theme: {},
    }),
    useUiConfigReady: () => true,
}));

function provider(registry: ExtensionRegistry) {
    return function Wrapper({ children }: { children: ReactNode }) {
        return (
            <ExtensionProvider registry={registry} humanSession>
                {children}
            </ExtensionProvider>
        );
    };
}

beforeEach(() => {
    clearPeopleCache();
});

afterEach(() => {
    clearPeopleCache();
    vi.unstubAllGlobals();
});

describe("usePeople from a contributed source", () => {
    it("loads from the first contributed source and reuses the session cache", async () => {
        const load = vi.fn(async (orgId: string): Promise<Person[]> => [
            { actorId: `user:${orgId}_ana`, name: "Ana Souza" },
            {
                actorId: `user:${orgId}_bruno`,
                name: "Bruno Lima",
                email: "bruno@example.com",
            },
        ]);
        const ignored = vi.fn(async (): Promise<Person[]> => [
            { actorId: "user:other", name: "Other" },
        ]);
        const registry = createExtensionRegistry()
            .peopleSource({ id: "zeta-directory", load: ignored })
            .peopleSource({ id: "alpha-directory", load })
            .build();
        const wrapper = provider(registry);
        const first = renderHook(() => usePeople("org_1"), { wrapper });

        expect(first.result.current.loading).toBe(true);
        expect(first.result.current.people).toEqual([]);
        expect(first.result.current.error).toBeNull();

        await waitFor(() => expect(first.result.current.loading).toBe(false));
        expect(first.result.current.people).toEqual([
            { actorId: "user:org_1_ana", name: "Ana Souza" },
            {
                actorId: "user:org_1_bruno",
                name: "Bruno Lima",
                email: "bruno@example.com",
            },
        ]);
        expect(first.result.current.error).toBeNull();
        expect(load).toHaveBeenCalledTimes(1);
        expect(load).toHaveBeenCalledWith("org_1");
        expect(ignored).not.toHaveBeenCalled();

        const second = renderHook(() => usePeople("org_1"), { wrapper });
        expect(second.result.current.people).toEqual(
            first.result.current.people,
        );
        expect(second.result.current.loading).toBe(false);
        expect(load).toHaveBeenCalledTimes(1);

        first.unmount();
        second.unmount();
    });

    it("shares one in-flight load between concurrent consumers", async () => {
        let resolve: (people: Person[]) => void = () => undefined;
        const load = vi.fn(
            (_orgId: string) =>
                new Promise<Person[]>((done) => {
                    resolve = done;
                }),
        );
        const registry = createExtensionRegistry()
            .peopleSource({ id: "directory", load })
            .build();
        const wrapper = provider(registry);
        const first = renderHook(() => usePeople("org_1"), { wrapper });
        const second = renderHook(() => usePeople("org_1"), { wrapper });

        await waitFor(() => expect(load).toHaveBeenCalledTimes(1));
        expect(first.result.current.loading).toBe(true);
        expect(second.result.current.loading).toBe(true);

        await act(async () => {
            resolve([{ actorId: "user:ana", name: "Ana Souza" }]);
        });

        await waitFor(() => {
            expect(first.result.current.people).toEqual([
                { actorId: "user:ana", name: "Ana Souza" },
            ]);
            expect(second.result.current.people).toEqual([
                { actorId: "user:ana", name: "Ana Souza" },
            ]);
        });
        expect(load).toHaveBeenCalledTimes(1);

        first.unmount();
        second.unmount();
    });

    it("returns no people and an error when the source rejects, and refresh retries", async () => {
        const server = new FakeServer().install();
        const load = vi
            .fn<(orgId: string) => Promise<Person[]>>()
            .mockRejectedValueOnce(new Error("directory offline"))
            .mockResolvedValueOnce([
                { actorId: "user:ana", name: "Ana Souza" },
            ]);
        const registry = createExtensionRegistry()
            .peopleSource({ id: "directory", load })
            .build();
        const wrapper = provider(registry);
        const { result, unmount } = renderHook(() => usePeople("org_1"), {
            wrapper,
        });

        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.people).toEqual([]);
        expect(result.current.error?.message).toBe("directory offline");
        expect(server.calls).toHaveLength(0);

        act(() => result.current.refresh());
        expect(result.current.loading).toBe(true);
        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.people).toEqual([
            { actorId: "user:ana", name: "Ana Souza" },
        ]);
        expect(result.current.error).toBeNull();
        expect(load).toHaveBeenCalledTimes(2);

        unmount();
    });

    it("refresh invalidates the cached list and fetches again", async () => {
        const load = vi
            .fn<(orgId: string) => Promise<Person[]>>()
            .mockResolvedValueOnce([{ actorId: "user:ana", name: "Ana Souza" }])
            .mockResolvedValueOnce([
                { actorId: "user:ana", name: "Ana Souza" },
                { actorId: "user:bruno", name: "Bruno Lima" },
            ]);
        const registry = createExtensionRegistry()
            .peopleSource({ id: "directory", load })
            .build();
        const wrapper = provider(registry);
        const { result, unmount } = renderHook(() => usePeople("org_1"), {
            wrapper,
        });

        await waitFor(() => expect(result.current.people).toHaveLength(1));
        act(() => result.current.refresh());
        expect(result.current.loading).toBe(true);
        expect(result.current.people).toEqual([]);
        await waitFor(() => expect(result.current.people).toHaveLength(2));
        expect(result.current.loading).toBe(false);
        expect(result.current.error).toBeNull();
        expect(load).toHaveBeenCalledTimes(2);

        unmount();
    });

    it("reloads for a new organization and keeps each organization cached", async () => {
        const load = vi.fn(async (orgId: string): Promise<Person[]> => [
            {
                actorId: `user:${orgId}`,
                name: orgId === "org_1" ? "Ana Org One" : "Bruno Org Two",
            },
        ]);
        const registry = createExtensionRegistry()
            .peopleSource({ id: "directory", load })
            .build();
        const wrapper = provider(registry);
        const { result, rerender, unmount } = renderHook(
            ({ orgId }: { orgId: string }) => usePeople(orgId),
            { initialProps: { orgId: "org_1" }, wrapper },
        );

        await waitFor(() =>
            expect(result.current.people).toEqual([
                { actorId: "user:org_1", name: "Ana Org One" },
            ]),
        );

        rerender({ orgId: "org_2" });
        expect(result.current.people).toEqual([]);
        expect(result.current.loading).toBe(true);
        await waitFor(() =>
            expect(result.current.people).toEqual([
                { actorId: "user:org_2", name: "Bruno Org Two" },
            ]),
        );
        expect(load).toHaveBeenCalledTimes(2);
        expect(load).toHaveBeenNthCalledWith(1, "org_1");
        expect(load).toHaveBeenNthCalledWith(2, "org_2");

        rerender({ orgId: "org_1" });
        expect(result.current.people).toEqual([
            { actorId: "user:org_1", name: "Ana Org One" },
        ]);
        expect(result.current.loading).toBe(false);
        expect(load).toHaveBeenCalledTimes(2);

        unmount();
    });

    it("stays idle without an organization", () => {
        const load = vi.fn<(orgId: string) => Promise<Person[]>>();
        const registry = createExtensionRegistry()
            .peopleSource({ id: "directory", load })
            .build();
        const wrapper = provider(registry);
        const { result, unmount } = renderHook(() => usePeople("  "), {
            wrapper,
        });

        expect(result.current.people).toEqual([]);
        expect(result.current.loading).toBe(false);
        expect(result.current.error).toBeNull();
        act(() => result.current.refresh());
        expect(result.current.loading).toBe(false);
        expect(load).not.toHaveBeenCalled();

        unmount();
    });
});

describe("usePeople fallback to organization members", () => {
    it("paginates, deduplicates and sorts the members without a source", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/members", (call) => {
                if (call.url.includes("cursor=cursor_2")) {
                    return {
                        status: 200,
                        body: {
                            items: [
                                {
                                    department_id: "dep_2",
                                    actor_ids: ["user:usr_ana", "user:usr_carla"],
                                    actors: [
                                        {
                                            actor_id: "user:usr_ana",
                                            display_name: "Ana Duplicate",
                                        },
                                        {
                                            actor_id: "user:usr_carla",
                                            display_name: "  Carla Souza  ",
                                        },
                                    ],
                                },
                            ],
                            next_cursor: null,
                        },
                    };
                }
                return {
                    status: 200,
                    body: {
                        items: [
                            {
                                department_id: "dep_1",
                                actor_ids: [
                                    "user:usr_bruno",
                                    "user:usr_ana",
                                    "user:usr_davi",
                                    " ",
                                ],
                                actors: [
                                    {
                                        actor_id: "user:usr_bruno",
                                        display_name: "Bruno Lima",
                                    },
                                    {
                                        actor_id: "user:usr_ana",
                                        display_name: "Ana Souza",
                                    },
                                    {
                                        actor_id: "user:usr_davi",
                                        display_name: null,
                                    },
                                ],
                            },
                        ],
                        next_cursor: "cursor_2",
                    },
                };
            })
            .install();

        const { result, unmount } = renderHook(() => usePeople("org_1"));

        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.error).toBeNull();
        expect(result.current.people).toEqual([
            { actorId: "user:usr_ana", name: "Ana Souza" },
            { actorId: "user:usr_bruno", name: "Bruno Lima" },
            { actorId: "user:usr_carla", name: "Carla Souza" },
            { actorId: "user:usr_davi", name: "usr_davi" },
        ]);
        const calls = server.callsFor("GET", "/admin/v1/orgs/org_1/members");
        expect(calls).toHaveLength(2);
        expect(calls[0]?.url).toBe(
            "/admin/v1/orgs/org_1/members?limit=200",
        );
        expect(calls[1]?.url).toBe(
            "/admin/v1/orgs/org_1/members?limit=200&cursor=cursor_2",
        );

        unmount();
    });

    it("returns no people and an error when the fallback request fails", async () => {
        new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 403,
                body: {
                    code: "forbidden",
                    message: "the identity cannot list members",
                    details: null,
                },
            })
            .install();

        const { result, unmount } = renderHook(() => usePeople("org_1"));

        await waitFor(() => expect(result.current.loading).toBe(false));
        expect(result.current.people).toEqual([]);
        expect(result.current.error?.message).toBe(
            "the identity cannot list members",
        );

        unmount();
    });
});

describe("listOrgPeople", () => {
    it("stops on a repeated cursor and ignores malformed groups", async () => {
        const server = new FakeServer()
            .respond("GET", "/admin/v1/orgs/org_1/members", {
                status: 200,
                body: {
                    items: [
                        {
                            department_id: "dep_1",
                            actor_ids: ["user:ana", null, 3],
                            actors: [
                                {
                                    actor_id: "user:ana",
                                    display_name: "Ana",
                                },
                            ],
                        },
                        null,
                        { department_id: "dep_2", actor_ids: "not-a-list" },
                    ],
                    next_cursor: "again",
                },
            })
            .install();

        await expect(listOrgPeople("org_1")).resolves.toEqual([
            { actorId: "user:ana", name: "Ana" },
        ]);
        expect(
            server.callsFor("GET", "/admin/v1/orgs/org_1/members"),
        ).toHaveLength(2);
    });

    it("returns an empty list for an empty organization and formats fallback names", async () => {
        const server = new FakeServer().install();

        await expect(listOrgPeople("  ")).resolves.toEqual([]);
        expect(server.calls).toHaveLength(0);
        expect(personNameFallback("user:usr_ana")).toBe("usr_ana");
        expect(personNameFallback("user:")).toBe("user:");
        expect(personNameFallback("plain")).toBe("plain");
    });
});
