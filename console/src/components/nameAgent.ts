
import { useSyncExternalStore } from "react";

type Published = { agent: string; name: string };

let current: Published | null = null;
const listeners = new Set<() => void>();

function inscrever(listener: () => void): () => void {
    listeners.add(listener);
    return () => {
        listeners.delete(listener);
    };
}

export function publishNameAgent(agent: string, name: string): void {
    if (current?.agent === agent && current.name === name) return;
    current = { agent, name };
    listeners.forEach((listener) => listener());
}

export function nameAgentPublished(agent: string): string | null {
    return current?.agent === agent ? current.name : null;
}

export function useNameAgent(agent: string | undefined): string | null {
    useSyncExternalStore(inscrever, () => current);
    return agent ? nameAgentPublished(agent) : null;
}
