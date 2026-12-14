import { useCallback, useEffect, useState } from "react";

const drafts = new Map<string, string>();

export function draftForKey(key: string): string {
    return drafts.get(key) ?? "";
}

export function storeDraft(key: string, value: string): void {
    if (value === "") drafts.delete(key);
    else drafts.set(key, value);
}

export function clearDraft(key: string): void {
    drafts.delete(key);
}

export function resetDrafts(): void {
    drafts.clear();
}

export function useDraft(key: string | null) {
    const [draft, setDraftState] = useState(() => (key === null ? "" : draftForKey(key)));

    useEffect(() => {
        setDraftState(key === null ? "" : draftForKey(key));
    }, [key]);

    const setDraft = useCallback(
        (value: string) => {
            if (key !== null) storeDraft(key, value);
            setDraftState(value);
        },
        [key],
    );

    const clear = useCallback(() => {
        if (key !== null) clearDraft(key);
        setDraftState("");
    }, [key]);

    return { draft, setDraft, clear };
}
