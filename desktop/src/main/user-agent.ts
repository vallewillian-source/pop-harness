import { USER_AGENT_TOKEN } from "./constants.js";

export function buildUserAgentSuffix(version: string, profileId: string): string {
    return ` ${USER_AGENT_TOKEN}/${version} (${profileId})`;
}

export function buildUserAgent(baseUserAgent: string, version: string, profileId: string): string {
    return `${baseUserAgent}${buildUserAgentSuffix(version, profileId)}`;
}
