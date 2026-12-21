import { useCallback, useRef, useState } from "react";
import { useRouter } from "expo-router";
import { createThread } from "@console/api/assistant";
import { ApiError } from "@console/api/client";
import { lastThreadByOrg } from "@console/components/assistant/threadMemory";
import { useI18n } from "../../../i18n";
import { botThreadPath } from "./botPaths";

export type NewThreadMode = "push" | "replace";

export type NewThreadState = {
    start: () => void;
    creating: boolean;
    error: string | null;
    disabled: boolean;
    clearError: () => void;
};

export function useNewThread(orgId: string, mode: NewThreadMode): NewThreadState {
    const router = useRouter();
    const { translate } = useI18n();
    const [creating, setCreating] = useState(false);
    const [error, setError] = useState<string | null>(null);
    const [disabled, setDisabled] = useState(false);
    const busy = useRef(false);

    const start = useCallback(() => {
        if (busy.current || disabled) return;
        busy.current = true;
        setCreating(true);
        setError(null);
        void createThread(orgId)
            .then((thread) => {
                lastThreadByOrg.set(orgId, thread.id);
                const target = botThreadPath(orgId, thread.id);
                if (mode === "replace") router.replace(target);
                else router.push(target);
            })
            .catch((failure: unknown) => {
                if (failure instanceof ApiError && failure.status === 404) {
                    setDisabled(true);
                } else {
                    setError(translate("assistant.error"));
                }
            })
            .finally(() => {
                busy.current = false;
                setCreating(false);
            });
    }, [disabled, mode, orgId, router, translate]);

    const clearError = useCallback(() => setError(null), []);

    return { start, creating, error, disabled, clearError };
}
