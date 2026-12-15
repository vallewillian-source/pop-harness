export const lastThreadByOrg = new Map<string, string | null>();

export function resetAssistantThreadMemory(): void {
    lastThreadByOrg.clear();
}
