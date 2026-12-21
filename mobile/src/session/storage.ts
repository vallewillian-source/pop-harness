import { platform, sessionStore as platformSessionStore } from "@console/platform";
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

function readSessionValue(key: string): string | null {
    try {
        return platformSessionStore().getItem(key);
    } catch {
        return null;
    }
}

function writeSessionValue(key: string, value: string): void {
    try {
        platformSessionStore().setItem(key, value);
    } catch {
        return;
    }
}

function removeSessionValue(key: string): void {
    try {
        platformSessionStore().removeItem(key);
    } catch {
        return;
    }
}

function readStorageValue(key: string): string | null {
    try {
        return platform().storage.getItem(key);
    } catch {
        return null;
    }
}

function writeStorageValue(key: string, value: string): void {
    try {
        platform().storage.setItem(key, value);
    } catch {
        return;
    }
}

export const sessionStore: SessionStorage = {
    async readSession() {
        return parseStoredSession(readSessionValue(SESSION_STORAGE_KEY));
    },
    async writeSession(session) {
        writeSessionValue(SESSION_STORAGE_KEY, serializeStoredSession(session));
    },
    async clearSession() {
        removeSessionValue(SESSION_STORAGE_KEY);
    },
    async readLastOrgId() {
        const value = readStorageValue(LAST_ORG_STORAGE_KEY)?.trim() ?? "";
        return value === "" ? null : value;
    },
    async writeLastOrgId(orgId) {
        writeStorageValue(LAST_ORG_STORAGE_KEY, orgId);
    },
    async readActiveTenant() {
        const value = readSessionValue(ACTIVE_TENANT_STORAGE_KEY)?.trim() ?? "";
        return value === "" ? null : value;
    },
    async writeActiveTenant(tenantId) {
        writeSessionValue(ACTIVE_TENANT_STORAGE_KEY, tenantId);
    },
    async clearActiveTenant() {
        removeSessionValue(ACTIVE_TENANT_STORAGE_KEY);
    },
};
