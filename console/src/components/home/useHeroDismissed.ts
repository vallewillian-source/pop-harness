import { useCallback, useEffect, useState } from "react";
import { useSession } from "../../session/Session";

export const HERO_DISMISSED_PREFIX = "poph-console.hero-dismissed";

export function heroDismissedKey(userId: string, orgId: string): string {
    return `${HERO_DISMISSED_PREFIX}.${userId}.${orgId}`;
}

function readFlag(key: string): boolean {
    try {
        return window.localStorage.getItem(key) === "true";
    } catch {
        return false;
    }
}

function writeFlag(key: string): void {
    try {
        window.localStorage.setItem(key, "true");
    } catch {
        return;
    }
}

export type HeroDismissed = {
    dismissed: boolean;
    dismiss: () => void;
};

export function useHeroDismissed(orgId: string): HeroDismissed {
    const { session } = useSession();
    const userId = session?.user?.id ?? "token";
    const key = heroDismissedKey(userId, orgId);
    const [dismissed, setDismissed] = useState<boolean>(() => readFlag(key));

    useEffect(() => {
        setDismissed(readFlag(key));
    }, [key]);

    const dismiss = useCallback(() => {
        writeFlag(key);
        setDismissed(true);
    }, [key]);

    return { dismissed, dismiss };
}
