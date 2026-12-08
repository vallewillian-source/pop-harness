/**
 * Thread last shown per org, shared by every POP Bot instance (the shell panel and the
 * inbox tab), so moving the POP Bot between them keeps the same conversation.
 */
export const lastThreadByOrg = new Map<string, string | null>();

export function resetAssistantThreadMemory(): void {
    lastThreadByOrg.clear();
}
