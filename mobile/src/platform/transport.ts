import { platform, type Platform, type PlatformFetch } from "@console/platform";
import { mobileConfig } from "./config";
import { storage, sessionStorage } from "./storage";
import { appFocus } from "./appFocus";

const defaults = platform();

export const fetch: PlatformFetch = (input, init) => defaults.fetch(input, init);
export const streamFetch: PlatformFetch = (input, init) => defaults.streamFetch(input, init);
export const apiBase: string = mobileConfig.apiBase;
export const authBase: string = mobileConfig.authBase;
export const documentLanguage = defaults.documentLanguage;
export const navigateHard = defaults.navigateHard;
export const download = defaults.download;

export const mobilePlatform: Platform = {
    storage,
    sessionStorage,
    appFocus,
    documentLanguage,
    navigateHard,
    download,
    fetch,
    streamFetch,
    imageUrls: defaults.imageUrls,
    apiBase,
    authBase,
};
