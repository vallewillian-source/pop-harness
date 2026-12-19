import { useEffect, useState } from "react";
import type { DesktopBridge, ServerState } from "../shared/bridge";

export type ServerStateResult =
    | { status: "loading" }
    | { status: "ready"; state: ServerState }
    | { status: "unavailable" };

export function readBridge(): DesktopBridge | undefined {
    if (typeof window === "undefined") {
        return undefined;
    }
    return window.desktop;
}

export function useServerState(): ServerStateResult {
    const [result, setResult] = useState<ServerStateResult>({ status: "loading" });
    useEffect(() => {
        const bridge = readBridge();
        if (bridge === undefined || typeof bridge.getServer !== "function") {
            setResult({ status: "unavailable" });
            return;
        }
        let active = true;
        bridge
            .getServer()
            .then((state) => {
                if (active) {
                    setResult({ status: "ready", state });
                }
            })
            .catch(() => {
                if (active) {
                    setResult({ status: "unavailable" });
                }
            });
        return () => {
            active = false;
        };
    }, []);
    return result;
}
