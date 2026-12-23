export type AudioSessionListener = (
    activeId: string | null,
    previousId: string | null,
) => void;

export type AudioSession = {
    acquire: (id: string) => void;
    release: (id: string) => void;
    stopAll: () => void;
    activeId: () => string | null;
    subscribe: (listener: AudioSessionListener) => () => void;
};

export function createAudioSession(): AudioSession {
    let active: string | null = null;
    const listeners = new Set<AudioSessionListener>();

    function notify(previousId: string | null): void {
        for (const listener of [...listeners]) {
            try {
                listener(active, previousId);
            } catch {
                continue;
            }
        }
    }

    return {
        acquire(id: string): void {
            if (id === "") return;
            if (active === id) return;
            const previousId = active;
            active = id;
            notify(previousId);
        },
        release(id: string): void {
            if (active === null || active !== id) return;
            const previousId = active;
            active = null;
            notify(previousId);
        },
        stopAll(): void {
            if (active === null) return;
            const previousId = active;
            active = null;
            notify(previousId);
        },
        activeId(): string | null {
            return active;
        },
        subscribe(listener: AudioSessionListener): () => void {
            listeners.add(listener);
            return () => {
                listeners.delete(listener);
            };
        },
    };
}

export const audioSession: AudioSession = createAudioSession();
