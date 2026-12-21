import * as SecureStore from "expo-secure-store";
import {
    ACTIVE_TENANT_STORAGE_KEY,
    LAST_ORG_STORAGE_KEY,
    SESSION_STORAGE_KEY,
    parseStoredSession,
    serializeStoredSession,
    type SessionStorage,
} from "./storageCore";

export type { SessionScope, SessionStorage, StoredSession } from "./storageCore";
export {
    ACTIVE_TENANT_STORAGE_KEY,
    LAST_ORG_STORAGE_KEY,
    SESSION_STORAGE_KEY,
} from "./storageCore";

async function readKey(key: string): Promise<string | null> {
    try {
        return await SecureStore.getItemAsync(key);
    } catch {
        return null;
    }
}

async function writeKey(key: string, value: string): Promise<void> {
    try {
        await SecureStore.setItemAsync(key, value);
    } catch {
        return;
    }
}

async function removeKey(key: string): Promise<void> {
    try {
        await SecureStore.deleteItemAsync(key);
    } catch {
        return;
    }
}

export const sessionStore: SessionStorage = {
    async readSession() {
        return parseStoredSession(await readKey(SESSION_STORAGE_KEY));
    },
    async writeSession(session) {
        await writeKey(SESSION_STORAGE_KEY, serializeStoredSession(session));
    },
    async clearSession() {
        await removeKey(SESSION_STORAGE_KEY);
    },
    async readLastOrgId() {
        const value = (await readKey(LAST_ORG_STORAGE_KEY))?.trim() ?? "";
        return value === "" ? null : value;
    },
    async writeLastOrgId(orgId) {
        await writeKey(LAST_ORG_STORAGE_KEY, orgId);
    },
    async readActiveTenant() {
        const value = (await readKey(ACTIVE_TENANT_STORAGE_KEY))?.trim() ?? "";
        return value === "" ? null : value;
    },
    async writeActiveTenant(tenantId) {
        await writeKey(ACTIVE_TENANT_STORAGE_KEY, tenantId);
    },
    async clearActiveTenant() {
        await removeKey(ACTIVE_TENANT_STORAGE_KEY);
    },
};
