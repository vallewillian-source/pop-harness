import { useCallback, useEffect, useState } from "react";
import { getInstanceModel, type InstanceModel } from "../../api/instanceModel";

export type InstanceModelStatus = "disabled" | "loading" | "unavailable" | "ready";

export type InstanceModelState = {
    status: InstanceModelStatus;
    model: InstanceModel | null;
    refresh: () => void;
    setModel: (model: InstanceModel) => void;
};

export function useInstanceModel(enabled: boolean): InstanceModelState {
    const [status, setStatus] = useState<InstanceModelStatus>(enabled ? "loading" : "disabled");
    const [model, setModelState] = useState<InstanceModel | null>(null);
    const [tick, setTick] = useState(0);

    useEffect(() => {
        if (!enabled) {
            setStatus("disabled");
            setModelState(null);
            return;
        }
        let alive = true;
        setStatus((current) => (current === "ready" ? current : "loading"));
        getInstanceModel()
            .then((loaded) => {
                if (!alive) return;
                setModelState(loaded);
                setStatus("ready");
            })
            .catch(() => {
                if (!alive) return;
                setModelState(null);
                setStatus("unavailable");
            });
        return () => {
            alive = false;
        };
    }, [enabled, tick]);

    const refresh = useCallback(() => setTick((value) => value + 1), []);
    const setModel = useCallback((next: InstanceModel) => {
        setModelState(next);
        setStatus("ready");
    }, []);

    return { status, model, refresh, setModel };
}
