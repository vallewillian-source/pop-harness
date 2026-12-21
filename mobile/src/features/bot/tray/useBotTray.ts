import { useCallback, useEffect, useRef, useState } from "react";
import {
    approveTray,
    deleteTrayItem,
    isReauthRequired,
    listTray,
    type AssistantTrayItem,
} from "@console/api/assistant";
import { useI18n } from "../../../i18n";
import { verifyPassword } from "../reauth/reauth";
import { appendBotMessages } from "../thread/threadMessages";
import { useBotTrayUpdate } from "./trayUpdates";

export type TrayLoadState = "loading" | "ready" | "error";

export type TrayReauthState = {
    open: boolean;
    ids: string[];
    error: string | null;
    busy: boolean;
};

const CLOSED_REAUTH: TrayReauthState = {
    open: false,
    ids: [],
    error: null,
    busy: false,
};

let systemSequence = 0;

function systemMessageId(): string {
    systemSequence += 1;
    return `system-tray-${Date.now()}-${systemSequence}`;
}

export type BotTrayState = {
    items: AssistantTrayItem[];
    loadState: TrayLoadState;
    busy: boolean;
    actionError: string | null;
    reauth: TrayReauthState;
    reload: () => void;
    approve: (ids: string[]) => Promise<void>;
    dismiss: (itemId: string) => Promise<void>;
    confirmReauth: (email: string, password: string) => Promise<void>;
    cancelReauth: () => void;
};

export function useBotTray(orgId: string, threadId: string): BotTrayState {
    const { translate } = useI18n();
    const streamItems = useBotTrayUpdate(threadId);
    const [items, setItems] = useState<AssistantTrayItem[]>([]);
    const [loadState, setLoadState] = useState<TrayLoadState>("loading");
    const [reloadKey, setReloadKey] = useState(0);
    const [busy, setBusy] = useState(false);
    const [actionError, setActionError] = useState<string | null>(null);
    const [reauth, setReauth] = useState<TrayReauthState>(CLOSED_REAUTH);
    const busyRef = useRef(false);

    useEffect(() => {
        let alive = true;
        setItems([]);
        setLoadState("loading");
        setActionError(null);
        setReauth(CLOSED_REAUTH);
        listTray(orgId, threadId)
            .then((list) => {
                if (!alive) return;
                setItems(Array.isArray(list?.items) ? list.items : []);
                setLoadState("ready");
            })
            .catch(() => {
                if (!alive) return;
                setLoadState("error");
            });
        return () => {
            alive = false;
        };
    }, [orgId, threadId, reloadKey]);

    useEffect(() => {
        if (streamItems === null) return;
        setItems(streamItems);
        setLoadState("ready");
    }, [streamItems]);

    const applyResult = useCallback(
        (result: { items: AssistantTrayItem[]; applied: number; stale: number }) => {
            setItems(Array.isArray(result.items) ? result.items : []);
            if (result.applied > 0) {
                appendBotMessages(threadId, [
                    {
                        id: systemMessageId(),
                        role: "system",
                        text:
                            result.applied === 1
                                ? translate("assistant.appliedOne")
                                : translate("assistant.appliedMany", { count: result.applied }),
                        createdAt: Date.now(),
                    },
                ]);
            }
            if (result.stale > 0) {
                appendBotMessages(threadId, [
                    {
                        id: systemMessageId(),
                        role: "system",
                        text: translate("assistant.trayStale"),
                        createdAt: Date.now(),
                    },
                ]);
            }
        },
        [threadId, translate],
    );

    const approve = useCallback(
        async (ids: string[]) => {
            if (ids.length === 0 || busyRef.current) return;
            busyRef.current = true;
            setBusy(true);
            setActionError(null);
            try {
                const result = await approveTray(orgId, threadId, ids);
                applyResult(result);
                setReauth(CLOSED_REAUTH);
            } catch (failure) {
                if (isReauthRequired(failure)) {
                    setReauth({ open: true, ids, error: null, busy: false });
                } else {
                    setActionError(translate("assistant.error"));
                }
            } finally {
                busyRef.current = false;
                setBusy(false);
            }
        },
        [applyResult, orgId, threadId, translate],
    );

    const dismiss = useCallback(
        async (itemId: string) => {
            if (itemId === "" || busyRef.current) return;
            busyRef.current = true;
            setBusy(true);
            setActionError(null);
            try {
                await deleteTrayItem(orgId, threadId, itemId);
                setItems((previous) => previous.filter((item) => item.id !== itemId));
            } catch {
                setActionError(translate("assistant.error"));
            } finally {
                busyRef.current = false;
                setBusy(false);
            }
        },
        [orgId, threadId, translate],
    );

    const confirmReauth = useCallback(
        async (email: string, password: string) => {
            const ids = reauth.ids;
            if (ids.length === 0 || busyRef.current) return;
            busyRef.current = true;
            setBusy(true);
            setReauth((current) => ({ ...current, busy: true, error: null }));
            try {
                let authTime: number | null = null;
                try {
                    authTime = await verifyPassword(email, password);
                } catch {
                    setReauth((current) => ({
                        ...current,
                        busy: false,
                        error: translate("assistant.reauthFailed"),
                    }));
                    return;
                }
                try {
                    const result = await approveTray(orgId, threadId, ids, authTime);
                    applyResult(result);
                    setReauth(CLOSED_REAUTH);
                } catch (failure) {
                    setReauth((current) => ({
                        ...current,
                        busy: false,
                        error: translate(
                            isReauthRequired(failure)
                                ? "assistant.reauthFailed"
                                : "assistant.error",
                        ),
                    }));
                }
            } finally {
                busyRef.current = false;
                setBusy(false);
            }
        },
        [applyResult, orgId, reauth.ids, threadId, translate],
    );

    const reload = useCallback(() => {
        setReloadKey((value) => value + 1);
    }, []);

    const cancelReauth = useCallback(() => {
        if (busyRef.current) return;
        setReauth(CLOSED_REAUTH);
    }, []);

    return {
        items,
        loadState,
        busy,
        actionError,
        reauth,
        reload,
        approve,
        dismiss,
        confirmReauth,
        cancelReauth,
    };
}
