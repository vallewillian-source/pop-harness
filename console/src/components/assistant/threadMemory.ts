/**
 * Thread last shown per org, shared by every assistant instance (the shell panel and the
 * inbox tab), so moving the assistant between them keeps the same conversation.
 */
export const lastThreadByOrg = new Map<string, string | null>();

export function resetAssistantThreadMemory(): void {
    lastThreadByOrg.clear();
}
