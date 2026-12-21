import AsyncStorage from "@react-native-async-storage/async-storage";
import * as SecureStore from "expo-secure-store";
import type { KeyValueStorage } from "@console/platform";

type AsyncBackend = {
    getItem(key: string): Promise<string | null>;
    setItem(key: string, value: string): Promise<void>;
    removeItem(key: string): Promise<void>;
};

function cachedStorage(backend: AsyncBackend): KeyValueStorage {
    const cache = new Map<string, string>();
    const hydrated = new Set<string>();
    return {
        getItem(key) {
            if (!hydrated.has(key)) {
                hydrated.add(key);
                void backend
                    .getItem(key)
                    .then((value) => {
                        if (value !== null && !cache.has(key)) cache.set(key, value);
                    })
                    .catch(() => undefined);
            }
            return cache.get(key) ?? null;
        },
        setItem(key, value) {
            cache.set(key, value);
            hydrated.add(key);
            void backend.setItem(key, value).catch(() => undefined);
        },
        removeItem(key) {
            cache.delete(key);
            hydrated.add(key);
            void backend.removeItem(key).catch(() => undefined);
        },
    };
}

const asyncStorageBackend: AsyncBackend = {
    getItem: (key) => AsyncStorage.getItem(key),
    setItem: (key, value) => AsyncStorage.setItem(key, value),
    removeItem: (key) => AsyncStorage.removeItem(key),
};

const secureStoreBackend: AsyncBackend = {
    getItem: (key) => SecureStore.getItemAsync(key),
    setItem: (key, value) => SecureStore.setItemAsync(key, value),
    removeItem: (key) => SecureStore.deleteItemAsync(key),
};

export const storage: KeyValueStorage = cachedStorage(asyncStorageBackend);
export const sessionStorage: KeyValueStorage = cachedStorage(secureStoreBackend);
