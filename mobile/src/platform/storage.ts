import { platform, type KeyValueStorage } from "@console/platform";

const defaults = platform();

export const storage: KeyValueStorage = defaults.storage;
export const sessionStorage: KeyValueStorage = defaults.sessionStorage;
