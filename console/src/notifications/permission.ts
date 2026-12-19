export type NotificationPermissionSource = {
    readonly permission?: NotificationPermission;
    requestPermission: (
        callback?: (permission: NotificationPermission) => void,
    ) => Promise<NotificationPermission> | NotificationPermission | void;
};

export type PermissionQuerySource = {
    query?: (descriptor: { name: string }) => Promise<PermissionStatus>;
};

export type PermissionObserverEnvironment = {
    notifications?: { readonly permission?: NotificationPermission } | null;
    permissions?: PermissionQuerySource | null;
    document?: Document | null;
};

function defaultNotificationSource(): NotificationPermissionSource | null {
    const notifications = globalThis.Notification;
    if (notifications === undefined || notifications === null) return null;
    return notifications as unknown as NotificationPermissionSource;
}

function validPermission(value: unknown): value is NotificationPermission {
    return value === "granted" || value === "denied" || value === "default";
}

export function currentNotificationPermission(
    source?: { readonly permission?: NotificationPermission } | null,
): NotificationPermission {
    const notifications =
        source === undefined ? defaultNotificationSource() : source;
    const permission = notifications?.permission;
    return validPermission(permission) ? permission : "default";
}

export function requestNotificationPermission(
    source?: NotificationPermissionSource | null,
): Promise<NotificationPermission> {
    const notifications = source === undefined ? defaultNotificationSource() : source;
    if (
        notifications === null ||
        notifications === undefined ||
        typeof notifications.requestPermission !== "function"
    ) {
        return Promise.resolve(currentNotificationPermission(notifications));
    }
    return new Promise<NotificationPermission>((resolve) => {
        let settled = false;
        const settle = (value: NotificationPermission) => {
            if (settled || !validPermission(value)) return;
            settled = true;
            resolve(value);
        };
        const callback = (value: NotificationPermission) => {
            settle(value);
        };
        try {
            const result = notifications.requestPermission(callback);
            if (
                result !== null &&
                typeof result === "object" &&
                typeof (result as PromiseLike<NotificationPermission>).then === "function"
            ) {
                (result as PromiseLike<NotificationPermission>).then(
                    (value) => settle(value),
                    () => settle("denied"),
                );
            } else if (result !== undefined) {
                settle(result as NotificationPermission);
            }
        } catch {
            if (!settled) {
                settled = true;
                resolve(currentNotificationPermission(notifications));
            }
        }
    });
}

function permissionFromState(state: PermissionState | string): NotificationPermission {
    if (state === "granted") return "granted";
    if (state === "denied") return "denied";
    return "default";
}

export function observeNotificationPermission(
    listener: (permission: NotificationPermission) => void,
    environment: PermissionObserverEnvironment = {},
): () => void {
    const notifications =
        environment.notifications === undefined
            ? defaultNotificationSource()
            : environment.notifications;
    const permissions =
        environment.permissions === undefined
            ? (globalThis.navigator?.permissions as PermissionQuerySource | undefined) ?? null
            : environment.permissions;
    const doc =
        environment.document === undefined
            ? typeof document !== "undefined"
                ? document
                : null
            : environment.document;
    let disposed = false;
    let detach: (() => void) | null = null;

    const emitCurrent = () => {
        if (disposed) return;
        listener(currentNotificationPermission(notifications));
    };

    const listenVisibility = () => {
        if (disposed || detach !== null) return;
        if (doc === null || typeof doc.addEventListener !== "function") return;
        doc.addEventListener("visibilitychange", emitCurrent);
        detach = () => doc.removeEventListener("visibilitychange", emitCurrent);
    };

    const attachStatus = (status: PermissionStatus) => {
        if (disposed) return;
        const onChange = () => {
            if (disposed) return;
            listener(permissionFromState(status.state));
        };
        if (typeof status.addEventListener === "function") {
            status.addEventListener("change", onChange);
            detach = () => status.removeEventListener("change", onChange);
            return;
        }
        if ("onchange" in status) {
            const previous = status.onchange;
            status.onchange = onChange;
            detach = () => {
                status.onchange = previous;
            };
            return;
        }
        listenVisibility();
    };

    const query = permissions?.query;
    if (typeof query === "function") {
        let pending: Promise<PermissionStatus> | null = null;
        try {
            pending = query.call(permissions, { name: "notifications" });
        } catch {
            pending = null;
        }
        if (pending !== null && typeof pending.then === "function") {
            pending.then(
                (status) => {
                    if (status === null || status === undefined) {
                        listenVisibility();
                        return;
                    }
                    attachStatus(status);
                },
                () => listenVisibility(),
            );
        } else {
            listenVisibility();
        }
    } else {
        listenVisibility();
    }

    return () => {
        disposed = true;
        const release = detach;
        detach = null;
        if (release !== null) release();
    };
}
