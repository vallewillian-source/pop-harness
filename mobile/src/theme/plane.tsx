import { createContext, useContext, type ReactNode } from "react";
import { tokensByMode, type ThemeMode } from "./tokens";

export type Plane = "background" | "card";
export type ControlState = "rest" | "active";

const PlaneContext = createContext<Plane>("background");

export function PlaneProvider({ plane, children }: { plane: Plane; children: ReactNode }) {
    return <PlaneContext.Provider value={plane}>{children}</PlaneContext.Provider>;
}

export function usePlane(): Plane {
    return useContext(PlaneContext);
}

export function controlBackground(plane: Plane, mode: ThemeMode, state: ControlState): string {
    const tokens = tokensByMode[mode];
    if (plane === "card") {
        if (state === "active") {
            return mode === "dark" ? tokens.popNeutralFillHover : tokens.popSurfaceHover;
        }
        return mode === "dark" ? tokens.popNeutralFill : tokens.popSurfaceCardControl;
    }
    return state === "active" ? tokens.popSurfaceHover : tokens.popSurfaceCard;
}
