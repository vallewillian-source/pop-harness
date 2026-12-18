import { afterEach, describe, expect, it, vi } from "vitest";
import { render, screen } from "@testing-library/react";
import { FakeServer } from "../testing/server";
import { DEFAULT_UI_CONFIG, type UiConfig, type UiModuleConfig } from "../ui/config";
import { UiConfigProvider, useUiConfigReady } from "../ui/UiConfigProvider";
import { createDirectoryExtension } from "./directory";
import {
    createExtensionRegistry,
    EMPTY_EXTENSION_REGISTRY,
    ExtensionProvider,
    ExtensionTeamDepartmentProvider,
    ExtensionTeamSlots,
    registerUiModuleExtensions,
    useExtensionTeamDepartment,
    useExtensions,
    type ExtensionRegistry,
} from "./registry";

function RegistryProbe() {
    const ready = useUiConfigReady();
    const { routes, companyTabs, teamSlots } = useExtensions();
    return (
        <p>{`${ready ? "ready" : "loading"}:${routes.length}:${companyTabs.length}:${teamSlots.length}`}</p>
    );
}

function SlotProbe() {
    return (
        <>
            <RegistryProbe />
            <ExtensionTeamSlots />
        </>
    );
}

function DepartmentProbe() {
    const team = useExtensionTeamDepartment();
    return (
        <p>
            {team === null
                ? "no department"
                : `${team.orgId}:${team.department.id}:${team.department.name}`}
        </p>
    );
}

function PeopleProbe() {
    const ready = useUiConfigReady();
    const { peopleSources } = useExtensions();
    return (
        <p>{`${ready ? "ready" : "loading"}:people:${peopleSources.length}`}</p>
    );
}

function serveConfig(config: UiConfig): void {
    vi.stubGlobal(
        "fetch",
        vi.fn(async () => ({
            ok: true,
            json: async () => config,
        })),
    );
}

function renderProvider(
    registry: ExtensionRegistry,
    config: UiConfig,
    children = <RegistryProbe />,
    humanSession = true,
) {
    serveConfig(config);
    return render(
        <UiConfigProvider>
            <ExtensionProvider registry={registry} humanSession={humanSession}>
                {children}
            </ExtensionProvider>
        </UiConfigProvider>,
    );
}

function sampleRegistry(): ExtensionRegistry {
    return createExtensionRegistry()
        .route({ path: "/orgs/:orgId/extensions/probe", element: null })
        .companyTab({
            id: "extension-users",
            label: "Users",
            element: null,
            adminOnly: false,
        })
        .teamSlot({ id: "extension-team", element: null })
        .build();
}

afterEach(() => {
    vi.unstubAllGlobals();
});

describe("extension registry", () => {
    it("keeps the contributions in a deterministic order", () => {
        const registry = createExtensionRegistry()
            .route({ path: "/zeta", element: null })
            .route({ path: "/alpha", element: null })
            .companyTab({ id: "zeta", label: "Zeta", element: null, adminOnly: false })
            .companyTab({ id: "alpha", label: "Alpha", element: null, adminOnly: false })
            .teamSlot({ id: "zeta", element: null })
            .teamSlot({ id: "alpha", element: null })
            .build();

        expect(registry.routes.map((route) => route.path)).toEqual(["/alpha", "/zeta"]);
        expect(registry.companyTabs.map((tab) => tab.id)).toEqual(["alpha", "zeta"]);
        expect(registry.teamSlots.map((slot) => slot.id)).toEqual(["alpha", "zeta"]);
    });

    it("keeps people sources sorted by id and starts empty", () => {
        expect(EMPTY_EXTENSION_REGISTRY.peopleSources).toEqual([]);
        expect(createExtensionRegistry().build().peopleSources).toEqual([]);

        const zeta = async () => [];
        const alpha = async () => [];
        const registry = createExtensionRegistry()
            .peopleSource({ id: "zeta", load: zeta })
            .peopleSource({ id: "alpha", load: alpha })
            .peopleSource({ id: " middle ", load: zeta })
            .build();

        expect(registry.peopleSources.map((source) => source.id)).toEqual([
            "alpha",
            "middle",
            "zeta",
        ]);
        expect(registry.peopleSources[0]?.load).toBe(alpha);
        expect(registry.peopleSources[2]?.load).toBe(zeta);
    });

    it("rejects a duplicate and an empty people source id", () => {
        const load = async () => [];
        expect(() =>
            createExtensionRegistry()
                .peopleSource({ id: "directory-team", load })
                .peopleSource({ id: "directory-team", load }),
        ).toThrow("duplicate people source: directory-team");
        expect(() =>
            createExtensionRegistry().peopleSource({ id: " ", load }),
        ).toThrow("extension people source id must not be empty");
    });

    it("rejects a duplicate route", () => {
        expect(() =>
            createExtensionRegistry()
                .route({ path: "/probe", element: null })
                .route({ path: "/probe", element: null }),
        ).toThrow("duplicate extension route: /probe");
    });

    it("rejects a duplicate company tab", () => {
        expect(() =>
            createExtensionRegistry()
                .companyTab({
                    id: "users",
                    label: "Users",
                    element: null,
                    adminOnly: false,
                })
                .companyTab({
                    id: "users",
                    label: "People",
                    element: null,
                    adminOnly: true,
                }),
        ).toThrow("duplicate extension company tab: users");
    });

    it("rejects a duplicate team slot", () => {
        expect(() =>
            createExtensionRegistry()
                .teamSlot({ id: "users", element: null })
                .teamSlot({ id: "users", element: null }),
        ).toThrow("duplicate extension team slot: users");
    });

    it("rejects a relative route and an empty contribution id", () => {
        expect(() =>
            createExtensionRegistry().route({ path: "probe", element: null }),
        ).toThrow("extension route path must be absolute: probe");
        expect(() =>
            createExtensionRegistry().companyTab({
                id: " ",
                label: "Users",
                element: null,
                adminOnly: false,
            }),
        ).toThrow("extension company tab id must not be empty");
    });
});

describe("extension activation", () => {
    it("keeps the registry inactive until the runtime config resolves", async () => {
        let release: () => void = () => undefined;
        const pending = new Promise<void>((resolve) => {
            release = resolve;
        });
        vi.stubGlobal(
            "fetch",
            vi.fn(async () => {
                await pending;
                return {
                    ok: true,
                    json: async () => ({ ...DEFAULT_UI_CONFIG, pop_auth: true }),
                };
            }),
        );

        render(
            <UiConfigProvider>
                <ExtensionProvider registry={sampleRegistry()} humanSession>
                    <RegistryProbe />
                </ExtensionProvider>
            </UiConfigProvider>,
        );

        expect(screen.getByText("loading:0:0:0")).toBeInTheDocument();

        release();

        expect(await screen.findByText("ready:1:1:1")).toBeInTheDocument();
    });

    it("keeps the registry inactive when pop_auth is off", async () => {
        renderProvider(sampleRegistry(), { ...DEFAULT_UI_CONFIG, pop_auth: false });

        expect(await screen.findByText("ready:0:0:0")).toBeInTheDocument();
    });

    it("activates the registry once the runtime config carries pop_auth", async () => {
        renderProvider(sampleRegistry(), { ...DEFAULT_UI_CONFIG, pop_auth: true });

        expect(await screen.findByText("ready:1:1:1")).toBeInTheDocument();
    });

    it("renders the registered team drawer slots once active", async () => {
        const registry = createExtensionRegistry()
            .teamSlot({ id: "extension-team", element: <p>team slot body</p> })
            .build();

        renderProvider(registry, { ...DEFAULT_UI_CONFIG, pop_auth: true }, <SlotProbe />);

        expect(await screen.findByText("team slot body")).toBeInTheDocument();
    });

    it("does not render the team drawer slots while pop_auth is off", async () => {
        const registry = createExtensionRegistry()
            .teamSlot({ id: "extension-team", element: <p>team slot body</p> })
            .build();

        renderProvider(registry, { ...DEFAULT_UI_CONFIG, pop_auth: false }, <SlotProbe />);

        expect(await screen.findByText("ready:0:0:0")).toBeInTheDocument();
        expect(screen.queryByText("team slot body")).toBeNull();
    });

    it("keeps only the public routes active for a token-only session", async () => {
        const registry = createExtensionRegistry()
            .route({ path: "/invite", element: null, public: true })
            .route({ path: "/orgs/:orgId/extensions/probe", element: null })
            .companyTab({
                id: "extension-users",
                label: "Users",
                element: null,
                adminOnly: true,
            })
            .teamSlot({ id: "extension-team", element: null })
            .build();

        renderProvider(
            registry,
            { ...DEFAULT_UI_CONFIG, auth_mode: "token+external", pop_auth: true },
            <RegistryProbe />,
            false,
        );

        expect(await screen.findByText("ready:1:0:0")).toBeInTheDocument();
    });

    it("keeps only the module routes active when pop_auth is off", async () => {
        const module: UiModuleConfig = {
            id: "sample-mod",
            route: "samples",
            label: { "en-US": "Samples" },
            icon: "grid",
            assets: "/_sample-mod/",
            api: "/v1/sample-mod/",
            credential: "session",
        };
        const registry = registerUiModuleExtensions(createExtensionRegistry(), [module])
            .route({ path: "/probe", element: null })
            .build();

        renderProvider(registry, { ...DEFAULT_UI_CONFIG, pop_auth: false });

        expect(await screen.findByText("ready:2:0:0")).toBeInTheDocument();
    });

    it("keeps the public route active when pop_auth is off", async () => {
        const registry = createExtensionRegistry()
            .route({ path: "/invite", element: null, public: true })
            .companyTab({
                id: "extension-users",
                label: "Users",
                element: null,
                adminOnly: true,
            })
            .build();

        renderProvider(
            registry,
            { ...DEFAULT_UI_CONFIG, pop_auth: false },
            <RegistryProbe />,
            true,
        );

        expect(await screen.findByText("ready:1:0:0")).toBeInTheDocument();
    });

    it("activates people sources only with an active registry", async () => {
        const registry = createExtensionRegistry()
            .peopleSource({ id: "directory-team", load: async () => [] })
            .build();

        const active = renderProvider(
            registry,
            { ...DEFAULT_UI_CONFIG, pop_auth: true },
            <PeopleProbe />,
        );
        expect(await screen.findByText("ready:people:1")).toBeInTheDocument();
        active.unmount();

        const inactive = renderProvider(
            registry,
            { ...DEFAULT_UI_CONFIG, pop_auth: false },
            <PeopleProbe />,
        );
        expect(await screen.findByText("ready:people:0")).toBeInTheDocument();
        inactive.unmount();

        renderProvider(
            registry,
            { ...DEFAULT_UI_CONFIG, auth_mode: "token+external", pop_auth: true },
            <PeopleProbe />,
            false,
        );
        expect(await screen.findByText("ready:people:0")).toBeInTheDocument();
    });
});

describe("directory extension people source", () => {
    it("contributes the team endpoint mapped to actor ids", async () => {
        const server = new FakeServer()
            .respond("GET", "/v1/directory/team", {
                status: 200,
                body: {
                    people: [
                        { id: "usr_bruno", name: "Bruno Lima" },
                        { id: "usr_ana", name: "Ana Souza" },
                        { id: "usr_ana", name: "Ana Duplicate" },
                        { id: "user:usr_carla", name: "Carla Member" },
                        { id: "usr_davi", name: "" },
                        { id: "", name: "Ghost" },
                    ],
                },
            })
            .install();

        const registry = createDirectoryExtension("en-US");
        expect(registry.peopleSources.map((source) => source.id)).toEqual([
            "directory-team",
        ]);
        const source = registry.peopleSources[0];
        if (source === undefined) throw new Error("missing directory people source");
        const people = await source.load("org_1");

        expect(people).toEqual([
            { actorId: "user:usr_ana", name: "Ana Souza" },
            { actorId: "user:usr_bruno", name: "Bruno Lima" },
            { actorId: "user:usr_carla", name: "Carla Member" },
            { actorId: "user:usr_davi", name: "usr_davi" },
        ]);
        expect(server.callsFor("GET", "/v1/directory/team")).toHaveLength(1);
    });
});

describe("extension team department context", () => {
    it("hands the active department to a team slot that asks for it", async () => {
        const registry = createExtensionRegistry()
            .teamSlot({ id: "extension-team", element: <DepartmentProbe /> })
            .build();

        renderProvider(
            registry,
            { ...DEFAULT_UI_CONFIG, pop_auth: true },
            <ExtensionTeamDepartmentProvider
                value={{
                    orgId: "org_1",
                    department: { id: "dep_1", name: "Reception" },
                }}
            >
                <ExtensionTeamSlots />
            </ExtensionTeamDepartmentProvider>,
        );

        expect(
            await screen.findByText("org_1:dep_1:Reception"),
        ).toBeInTheDocument();
    });

    it("keeps a slot that ignores the context working without a provider", async () => {
        const registry = createExtensionRegistry()
            .teamSlot({ id: "extension-team", element: <DepartmentProbe /> })
            .build();

        renderProvider(
            registry,
            { ...DEFAULT_UI_CONFIG, pop_auth: true },
            <ExtensionTeamSlots />,
        );

        expect(await screen.findByText("no department")).toBeInTheDocument();
    });
});
