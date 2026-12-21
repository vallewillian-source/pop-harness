import { configurePlatform } from "@console/platform";
import { mobilePlatform } from "../platform/transport";

let initialized = false;

export function initPlatform(): void {
    if (initialized) return;
    initialized = true;
    configurePlatform(mobilePlatform);
}
