import { createContext, useContext } from "react";

/** The shell's own assistant panel, so a screen with its own assistant tab can take it over. */
export type AssistantDock = {
    open: boolean;
    close: () => void;
    /** Reopens it, e.g. when leaving a screen whose assistant tab was in use. */
    show: () => void;
};

export const AssistantDockContext = createContext<AssistantDock | null>(null);

export function useAssistantDockOptional(): AssistantDock | null {
    return useContext(AssistantDockContext);
}
