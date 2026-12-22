import { fetch as expoFetch } from "expo/fetch";
import type { Platform, PlatformFetch } from "@console/platform";
import { mobileConfig } from "./config.native";
import { storage, sessionStorage } from "./storage.native";
import { appFocus } from "./appFocus.native";
import { dataImageUrls } from "./imageDataUrl";

export const fetch: PlatformFetch = (input, init) =>
    expoFetch(input as string, init) as unknown as Promise<Response>;
export const streamFetch: PlatformFetch = (input, init) =>
    expoFetch(input as string, init) as unknown as Promise<Response>;
export const apiBase: string = mobileConfig.apiBase;
export const authBase: string = mobileConfig.authBase;
export const documentLanguage = {
    get: () => "",
    set: () => undefined,
};
export const navigateHard = (_url: string): void => undefined;
export const download = (_url: string, _name: string): void => undefined;

export const mobilePlatform: Platform = {
    storage,
    sessionStorage,
    appFocus,
    documentLanguage,
    navigateHard,
    download,
    fetch,
    streamFetch,
    imageUrls: dataImageUrls,
    apiBase,
    authBase,
};
