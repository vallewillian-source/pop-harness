import { refreshHumanSession, type HumanAuth } from "@console/session/human";

export type RefreshTransport = {
    refresh(): Promise<HumanAuth>;
};

export type SessionRefresher = () => Promise<HumanAuth>;

export const cookieRefreshTransport: RefreshTransport = {
    refresh: () => refreshHumanSession(),
};

export function createSessionRefresher(
    transport: RefreshTransport = cookieRefreshTransport,
): SessionRefresher {
    let pending: Promise<HumanAuth> | null = null;
    return () => {
        if (pending !== null) return pending;
        pending = transport
            .refresh()
            .finally(() => {
                pending = null;
            });
        return pending;
    };
}

export const refreshSession: SessionRefresher = createSessionRefresher();
