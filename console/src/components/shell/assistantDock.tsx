import { createContext, useContext } from "react";

export type AssistantDock = {
    open: boolean;
    close: () => void;
    show: () => void;
};

export const AssistantDockContext = createContext<AssistantDock | null>(null);

export function useAssistantDockOptional(): AssistantDock | null {
    return useContext(AssistantDockContext);
}
