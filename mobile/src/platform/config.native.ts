import Constants from "expo-constants";
import type { MobileConfig } from "./config";

function extraString(key: string): string {
    const extra = Constants.expoConfig?.extra as Record<string, unknown> | undefined;
    const value = extra?.[key];
    return typeof value === "string" ? value.trim().replace(/\/+$/, "") : "";
}

export const mobileConfig: MobileConfig = {
    apiBase: extraString("apiBase") || extraString("backendUrl"),
    authBase: extraString("authBase"),
    productName: extraString("productName") || "POP Harness",
};
