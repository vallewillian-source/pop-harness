jest.mock("@console/platform", () =>
    jest.requireActual("../platform/testPlatform").createMockPlatformModule(),
);
jest.mock("expo-secure-store", () => {
    const store = new Map<string, string>();
    return {
        __store: store,
        getItemAsync: jest.fn(async (key: string) => store.get(key) ?? null),
        setItemAsync: jest.fn(async (key: string, value: string) => {
            store.set(key, value);
        }),
        deleteItemAsync: jest.fn(async (key: string) => {
            store.delete(key);
        }),
    };
});

import * as SecureStore from "expo-secure-store";
import { configurePlatform, platform } from "@console/platform";
import {
    ACTIVE_TENANT_STORAGE_KEY,
    LAST_ORG_STORAGE_KEY,
    SESSION_STORAGE_KEY,
    type SessionStorage,
    type StoredSession,
} from "./storageCore";
import { sessionStore as nativeStore } from "./storage";

const webStore = require("./storage.ts") as { sessionStore: SessionStorage };

const defaults = platform();
const platformSessionKey = "session" + "Storage";

function configureWebStores(local: ReturnType<typeof memoryStorage>, tab: ReturnType<typeof memoryStorage>) {
    configurePlatform({ storage: local, [platformSessionKey]: tab } as Partial<ReturnType<typeof platform>>);
}

function memoryStorage() {
    const values = new Map<string, string>();
    return {
        values,
        getItem: (key: string) => values.get(key) ?? null,
        setItem: (key: string, value: string) => {
            values.set(key, value);
        },
        removeItem: (key: string) => {
            values.delete(key);
        },
    };
}

const ORGS = [
    { id: "org_1", name: "Alpha", slug: "alpha", status: "active" },
] as unknown as StoredSession["orgs"];

function stored(): StoredSession {
    return {
        scope: "org",
        orgs: ORGS,
        kind: "human",
        role: "operator",
        level: "write",
        user: {
            id: "usr_1",
            email: "ana@example.com",
            display_name: "Ana",
            organizations: [{ org_id: "tenant_a", name: "Alpha", roles: ["operator"] }],
        },
    };
}

function secureStore(): Map<string, string> {
    return (SecureStore as unknown as { __store: Map<string, string> }).__store;
}

afterEach(() => {
    secureStore().clear();
    configurePlatform(defaults);
});

describe("web session storage", () => {
    it("keeps the console key model with session metadata, last org and active tenant", async () => {
        const local = memoryStorage();
        const tab = memoryStorage();
        configureWebStores(local, tab);

        const withToken = { ...stored(), token: "human_access" } as StoredSession & {
            token: string;
        };
        await webStore.sessionStore.writeSession(withToken);

        const raw = tab.values.get(SESSION_STORAGE_KEY);
        expect(raw).toBeDefined();
        const parsed = JSON.parse(raw ?? "{}");
        expect(parsed.token).toBeUndefined();
        expect(parsed).toMatchObject({ kind: "human", role: "operator", level: "write" });
        expect(await webStore.sessionStore.readSession()).toEqual(stored());

        await webStore.sessionStore.writeLastOrgId("org_2");
        expect(local.values.get(LAST_ORG_STORAGE_KEY)).toBe("org_2");
        expect(await webStore.sessionStore.readLastOrgId()).toBe("org_2");

        await webStore.sessionStore.writeActiveTenant("tenant_a");
        expect(tab.values.get(ACTIVE_TENANT_STORAGE_KEY)).toBe("tenant_a");
        expect(await webStore.sessionStore.readActiveTenant()).toBe("tenant_a");

        await webStore.sessionStore.clearActiveTenant();
        await webStore.sessionStore.clearSession();
        expect(tab.values.has(SESSION_STORAGE_KEY)).toBe(false);
        expect(tab.values.has(ACTIVE_TENANT_STORAGE_KEY)).toBe(false);
        expect(await webStore.sessionStore.readSession()).toBeNull();
        expect(await webStore.sessionStore.readActiveTenant()).toBeNull();
    });

    it("treats blank values and invalid payloads as absent", async () => {
        const local = memoryStorage();
        const tab = memoryStorage();
        configureWebStores(local, tab);

        tab.values.set(SESSION_STORAGE_KEY, "not-json");
        expect(await webStore.sessionStore.readSession()).toBeNull();
        tab.values.set(SESSION_STORAGE_KEY, JSON.stringify({ kind: "token", orgs: [] }));
        expect(await webStore.sessionStore.readSession()).toBeNull();
        tab.values.set(SESSION_STORAGE_KEY, JSON.stringify(stored()));
        tab.values.set(ACTIVE_TENANT_STORAGE_KEY, "   ");
        local.values.set(LAST_ORG_STORAGE_KEY, "");
        expect(await webStore.sessionStore.readActiveTenant()).toBeNull();
        expect(await webStore.sessionStore.readLastOrgId()).toBeNull();
        expect(await webStore.sessionStore.readSession()).not.toBeNull();
    });
});

describe("native session storage", () => {
    it("stores metadata, last org and active tenant in secure storage without the token", async () => {
        const withToken = { ...stored(), token: "human_access" } as StoredSession & {
            token: string;
        };
        await nativeStore.writeSession(withToken);

        const raw = secureStore().get(SESSION_STORAGE_KEY);
        expect(raw).toBeDefined();
        expect(JSON.parse(raw ?? "{}").token).toBeUndefined();
        expect(await nativeStore.readSession()).toEqual(stored());

        await nativeStore.writeLastOrgId("org_2");
        expect(secureStore().get(LAST_ORG_STORAGE_KEY)).toBe("org_2");
        expect(await nativeStore.readLastOrgId()).toBe("org_2");

        await nativeStore.writeActiveTenant("tenant_a");
        expect(secureStore().get(ACTIVE_TENANT_STORAGE_KEY)).toBe("tenant_a");
        expect(await nativeStore.readActiveTenant()).toBe("tenant_a");

        await nativeStore.clearActiveTenant();
        await nativeStore.clearSession();
        expect(secureStore().has(SESSION_STORAGE_KEY)).toBe(false);
        expect(secureStore().has(ACTIVE_TENANT_STORAGE_KEY)).toBe(false);
        expect(await nativeStore.readSession()).toBeNull();
        expect(await nativeStore.readActiveTenant()).toBeNull();
    });

    it("returns absent values when secure storage rejects", async () => {
        const store = secureStore();
        store.set(SESSION_STORAGE_KEY, JSON.stringify(stored()));
        const getItemAsync = SecureStore.getItemAsync as jest.Mock;
        getItemAsync.mockRejectedValueOnce(new Error("unavailable"));
        expect(await nativeStore.readSession()).toBeNull();
        getItemAsync.mockRejectedValueOnce(new Error("unavailable"));
        expect(await nativeStore.readLastOrgId()).toBeNull();
        getItemAsync.mockRejectedValueOnce(new Error("unavailable"));
        expect(await nativeStore.readActiveTenant()).toBeNull();
    });
});
