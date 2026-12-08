import { createContext, useContext } from "react";

/** The shell's own POP Bot panel, so a screen with its own POP Bot tab can take it over. */
export type AssistantDock = {
    open: boolean;
    close: () => void;
    /** Reopens it, e.g. when leaving a screen whose POP Bot tab was in use. */
    show: () => void;
};

export const AssistantDockContext = createContext<AssistantDock | null>(null);

export function useAssistantDockOptional(): AssistantDock | null {
    return useContext(AssistantDockContext);
}
