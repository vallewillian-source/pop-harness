import {
    createContext,
    createElement,
    Fragment,
    useContext,
    useMemo,
    type ReactNode,
} from "react";
import { Navigate, Route, useParams } from "react-router-dom";
import { useI18n } from "../i18n";
import { useSession } from "../session/Session";
import type { UiModuleConfig } from "../ui/config";
import { useUiConfig, useUiConfigReady } from "../ui/UiConfigProvider";
import { ModuleScreen } from "./modules/ModuleScreen";
import "../styles/modules.css";

export type ExtensionRole = "admin" | "write";

export type ExtensionAccess = {
    role?: ExtensionRole;
    feature?: string;
};

export type ExtensionRoute = {
    path: string;
    element: ReactNode;
    access?: ExtensionAccess;
    public?: boolean;
    keepActive?: boolean;
};

export type ExtensionCompanyTab = {
    id: string;
    label: string;
    element: ReactNode;
    adminOnly: boolean;
};

export type ExtensionTeamSlot = {
    id: string;
    element: ReactNode;
};

export type ExtensionTeamDepartment = {
    orgId: string;
    department: {
        id: string;
        name: string;
    };
};

export type Person = {
    actorId: string;
    name: string;
    email?: string;
};

export type PeopleSource = {
    id: string;
    load(orgId: string): Promise<Person[]>;
};

export type ExtensionRegistry = {
    routes: readonly ExtensionRoute[];
    companyTabs: readonly ExtensionCompanyTab[];
    teamSlots: readonly ExtensionTeamSlot[];
    peopleSources: readonly PeopleSource[];
};

export const EMPTY_EXTENSION_REGISTRY: ExtensionRegistry = {
    routes: [],
    companyTabs: [],
    teamSlots: [],
    peopleSources: [],
};

const COMPANY_TAB_ID = /^[a-z0-9][a-z0-9-]*$/;

function compareText(left: string, right: string): number {
    return left < right ? -1 : left > right ? 1 : 0;
}

function requireText(kind: string, value: string): string {
    const clean = value.trim();
    if (clean === "") throw new Error(`extension ${kind} id must not be empty`);
    return clean;
}

export type ExtensionRegistryBuilder = {
    route(contribution: ExtensionRoute): ExtensionRegistryBuilder;
    companyTab(contribution: ExtensionCompanyTab): ExtensionRegistryBuilder;
    teamSlot(contribution: ExtensionTeamSlot): ExtensionRegistryBuilder;
    peopleSource(contribution: PeopleSource): ExtensionRegistryBuilder;
    build(): ExtensionRegistry;
};

export function createExtensionRegistry(): ExtensionRegistryBuilder {
    const routes: ExtensionRoute[] = [];
    const companyTabs: ExtensionCompanyTab[] = [];
    const teamSlots: ExtensionTeamSlot[] = [];
    const peopleSources: PeopleSource[] = [];

    const builder: ExtensionRegistryBuilder = {
        route(contribution) {
            const path = contribution.path.trim();
            if (!path.startsWith("/") || path === "/") {
                throw new Error(`extension route path must be absolute: ${contribution.path}`);
            }
            if (routes.some((entry) => entry.path === path)) {
                throw new Error(`duplicate extension route: ${path}`);
            }
            routes.push({ ...contribution, path });
            return builder;
        },
        companyTab(contribution) {
            const id = requireText("company tab", contribution.id);
            if (!COMPANY_TAB_ID.test(id)) {
                throw new Error(`extension company tab id is not a slug: ${contribution.id}`);
            }
            if (companyTabs.some((entry) => entry.id === id)) {
                throw new Error(`duplicate extension company tab: ${id}`);
            }
            companyTabs.push({ ...contribution, id });
            return builder;
        },
        teamSlot(contribution) {
            const id = requireText("team slot", contribution.id);
            if (teamSlots.some((entry) => entry.id === id)) {
                throw new Error(`duplicate extension team slot: ${id}`);
            }
            teamSlots.push({ ...contribution, id });
            return builder;
        },
        peopleSource(contribution) {
            const id = requireText("people source", contribution.id);
            if (peopleSources.some((entry) => entry.id === id)) {
                throw new Error(`duplicate people source: ${id}`);
            }
            peopleSources.push({ ...contribution, id });
            return builder;
        },
        build() {
            return {
                routes: [...routes].sort((left, right) => compareText(left.path, right.path)),
                companyTabs: [...companyTabs].sort((left, right) =>
                    compareText(left.id, right.id),
                ),
                teamSlots: [...teamSlots].sort((left, right) =>
                    compareText(left.id, right.id),
                ),
                peopleSources: [...peopleSources].sort((left, right) =>
                    compareText(left.id, right.id),
                ),
            };
        },
    };

    return builder;
}

const ExtensionContext = createContext<ExtensionRegistry>(EMPTY_EXTENSION_REGISTRY);
const EMPTY_FEATURES: readonly string[] = [];
const ExtensionFeaturesContext = createContext<readonly string[]>(EMPTY_FEATURES);
const TeamDepartmentContext = createContext<ExtensionTeamDepartment | null>(null);

export function ExtensionProvider({
    registry = EMPTY_EXTENSION_REGISTRY,
    features = EMPTY_FEATURES,
    humanSession = false,
    children,
}: {
    registry?: ExtensionRegistry;
    features?: readonly string[];
    humanSession?: boolean;
    children: ReactNode;
}) {
    const config = useUiConfig();
    const ready = useUiConfigReady();
    const popAuth = config.pop_auth;
    const active = useMemo(() => {
        if (!ready) return EMPTY_EXTENSION_REGISTRY;
        if (popAuth && humanSession) return registry;
        return {
            ...EMPTY_EXTENSION_REGISTRY,
            routes: registry.routes.filter(
                (route) => route.public === true || route.keepActive === true,
            ),
        };
    }, [humanSession, popAuth, ready, registry]);
    return (
        <ExtensionContext.Provider value={active}>
            <ExtensionFeaturesContext.Provider value={features}>
                {children}
            </ExtensionFeaturesContext.Provider>
        </ExtensionContext.Provider>
    );
}

export function useExtensions(): ExtensionRegistry {
    return useContext(ExtensionContext);
}

export function useExtensionFeatures(): readonly string[] {
    return useContext(ExtensionFeaturesContext);
}

export function extensionRouteElements(routes: readonly ExtensionRoute[]): ReactNode {
    return routes.map((contribution) => (
        <Route
            key={contribution.path}
            path={contribution.path}
            element={
                <ExtensionAccessGate access={contribution.access}>
                    {contribution.element}
                </ExtensionAccessGate>
            }
        />
    ));
}

export function protectedExtensionRouteElements(
    routes: readonly ExtensionRoute[],
): ReactNode {
    return extensionRouteElements(routes.filter((route) => route.public !== true));
}

export function publicExtensionRouteElements(
    routes: readonly ExtensionRoute[],
): ReactNode {
    return routes
        .filter((route) => route.public === true)
        .map((contribution) => (
            <Route
                key={contribution.path}
                path={contribution.path}
                element={contribution.element}
            />
        ));
}

export function ExtensionAccessGate({
    access,
    children,
}: {
    access?: ExtensionAccess;
    children: ReactNode;
}) {
    const { session, booting, canAdmin, canWrite } = useSession();
    const { orgId = "" } = useParams();
    const features = useExtensionFeatures();
    if (booting && session === null) return null;
    const role = access?.role;
    const allowedByRole =
        role === undefined || (role === "admin" ? canAdmin : canWrite);
    const feature = access?.feature;
    const allowedByFeature = feature === undefined || features.includes(feature);
    if (!allowedByRole || !allowedByFeature) {
        return (
            <Navigate
                to={orgId === "" ? "/" : `/orgs/${encodeURIComponent(orgId)}/inicio`}
                replace
            />
        );
    }
    return <>{children}</>;
}

export function visibleCompanyTabs(
    tabs: readonly ExtensionCompanyTab[],
    admin: boolean,
): ExtensionCompanyTab[] {
    return tabs.filter((tab) => admin || !tab.adminOnly);
}

export function ExtensionTeamDepartmentProvider({
    value,
    children,
}: {
    value: ExtensionTeamDepartment | null;
    children: ReactNode;
}) {
    return (
        <TeamDepartmentContext.Provider value={value}>
            {children}
        </TeamDepartmentContext.Provider>
    );
}

export function useExtensionTeamDepartment(): ExtensionTeamDepartment | null {
    return useContext(TeamDepartmentContext);
}

export function ExtensionTeamSlots() {
    const { teamSlots } = useExtensions();
    if (teamSlots.length === 0) return null;
    return (
        <>
            {teamSlots.map((slot) => (
                <Fragment key={slot.id}>{slot.element}</Fragment>
            ))}
        </>
    );
}

export function ModuleRouteScreen({ moduleId }: { moduleId: string }) {
    const { translate } = useI18n();
    return (
        <ModuleScreen
            moduleId={moduleId}
            messages={{
                loading: translate("navigation.moduleLoading"),
                unavailable: translate("navigation.moduleUnavailable"),
                denied: translate("navigation.moduleDenied"),
                disabled: translate("navigation.moduleDisabled"),
                mountError: translate("navigation.moduleMountError"),
                retry: translate("navigation.moduleRetry"),
            }}
        />
    );
}

export function registerUiModuleExtensions(
    builder: ExtensionRegistryBuilder,
    modules: readonly UiModuleConfig[],
): ExtensionRegistryBuilder {
    const seen = new Set<string>();
    for (const module of modules) {
        const base = `/orgs/:orgId/${module.route}`;
        for (const path of [base, `${base}/*`]) {
            if (seen.has(path)) continue;
            seen.add(path);
            builder.route({
                path,
                element: createElement(ModuleRouteScreen, { moduleId: module.id }),
                keepActive: true,
            });
        }
    }
    return builder;
}
