import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useLayoutEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { Outlet, useMatch } from "react-router-dom";
import { SofaIconButton, type SofaIconProps } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { matches, useMediaQuery } from "../../components/inbox/responsive";
import { useAssistantDockOptional } from "../../components/shell/assistantDock";
import { InboxList } from "./InboxList";
import "../../styles/inbox-workspace.css";

export const INBOX_PANEL_STORAGE_KEY = "poph-console.inbox-panel";

type InboxPanelState = "open" | "closed";
export type InboxPanelTab = "details" | "assistant";

type InboxPanelContextValue = {
    open: boolean;
    drawer: boolean;
    tab: InboxPanelTab;
    setTab: (tab: InboxPanelTab) => void;
    openPanel: () => void;
    closePanel: () => void;
    togglePanel: () => void;
};

const InboxPanelContext = createContext<InboxPanelContextValue | null>(null);
const InboxPanelSlotContext = createContext<HTMLElement | null>(null);

function readStoredPanel(): InboxPanelState | null {
    try {
        const stored = globalThis.localStorage?.getItem(INBOX_PANEL_STORAGE_KEY);
        return stored === "open" || stored === "closed" ? stored : null;
    } catch {
        return null;
    }
}

function persistPanel(state: InboxPanelState): void {
    try {
        globalThis.localStorage?.setItem(INBOX_PANEL_STORAGE_KEY, state);
    } catch {
        return;
    }
}

function initialPanelState(): InboxPanelState {
    return readStoredPanel() ?? (matches("(min-width: 1201px)") ? "open" : "closed");
}

export function useInboxPanelOptional(): InboxPanelContextValue | null {
    return useContext(InboxPanelContext);
}

export function useInboxPanel(): InboxPanelContextValue {
    const context = useInboxPanelOptional();
    if (context === null) {
        throw new Error("useInboxPanel must be used inside InboxWorkspace");
    }
    return context;
}

export function InboxPanelSlot({ children }: { children: ReactNode }) {
    const target = useContext(InboxPanelSlotContext);
    if (target === null) return <>{children}</>;
    return createPortal(children, target);
}

function IconPanelRight({ size = 16, ...rest }: SofaIconProps) {
    return (
        <svg
            width={size}
            height={size}
            viewBox="0 0 24 24"
            fill="none"
            stroke="currentColor"
            strokeWidth="1.8"
            strokeLinecap="round"
            strokeLinejoin="round"
            aria-hidden="true"
            {...rest}
        >
            <rect x="3" y="4" width="18" height="16" rx="2" />
            <path d="M15 4v16" />
        </svg>
    );
}

export function InboxPanelToggle({ className }: { className?: string }) {
    const { translate: t } = useI18n();
    const panel = useInboxPanelOptional();
    if (panel === null) return null;
    const { open, togglePanel } = panel;
    return (
        <SofaIconButton
            className={className}
            label={open ? t("inbox.closeDetailsPanel") : t("inbox.openDetailsPanel")}
            size={28}
            aria-expanded={open}
            aria-controls="poph-inbox-panel"
            onClick={togglePanel}
        >
            <IconPanelRight size={16} />
        </SofaIconButton>
    );
}

export function InboxWorkspaceEmpty() {
    const { translate: t } = useI18n();
    return (
        <div className="poph-inbox-workspace__empty">
            <p className="poph-inbox-workspace__empty-title">{t("inbox.selectConversationTitle")}</p>
            <p className="poph-inbox-workspace__empty-description">
                {t("inbox.selectConversationDescription")}
            </p>
        </div>
    );
}

export function InboxWorkspace() {
    const { translate: t } = useI18n();
    const [panel, setPanel] = useState<InboxPanelState>(initialPanelState);
    const [tab, setTab] = useState<InboxPanelTab>("details");
    const dock = useAssistantDockOptional();
    const [panelTarget, setPanelTarget] = useState<HTMLDivElement | null>(null);
    const drawer = useMediaQuery("(max-width: 1200px)");
    const stacked = useMediaQuery("(max-width: 768px)");

    const conversationMatch = useMatch("/orgs/:orgId/inbox/:conversationId");
    const internalMatch = useMatch("/orgs/:orgId/inbox/internal/*");
    const indexMatch = useMatch("/orgs/:orgId/inbox");
    const internalIndexMatch = useMatch("/orgs/:orgId/inbox/internal");
    const selected = conversationMatch !== null && internalMatch === null;
    const hasConversation = indexMatch === null && internalIndexMatch === null;
    const panelOpen = panel === "open" && selected;

    const apply = useCallback((next: InboxPanelState) => {
        setPanel(next);
        persistPanel(next);
    }, []);

    // Only one panel on the right: on a conversation the shell's assistant moves into the
    // panel's assistant tab (on load, and whenever the rail opens it here).
    const dockOpen = dock?.open ?? false;
    const closeDock = dock?.close;
    useLayoutEffect(() => {
        if (!selected || !dockOpen || closeDock === undefined) return;
        closeDock();
        setTab("assistant");
        apply("open");
    }, [selected, dockOpen, closeDock, apply]);

    // And back: leaving the conversation while its assistant tab is in use (to the list,
    // an internal chat or another screen) hands the assistant back to the shell.
    const assistantActive = panelOpen && tab === "assistant";
    const showDock = dock?.show;
    const showDockRef = useRef(showDock);
    showDockRef.current = showDock;
    const previous = useRef({ selected, active: assistantActive });
    useLayoutEffect(() => {
        const before = previous.current;
        previous.current = { selected, active: assistantActive };
        if (before.selected && !selected && before.active) showDockRef.current?.();
    }, [selected, assistantActive]);
    useEffect(
        () => () => {
            if (previous.current.active) showDockRef.current?.();
        },
        [],
    );

    const context = useMemo<InboxPanelContextValue>(
        () => ({
            open: panelOpen,
            drawer,
            tab,
            setTab,
            openPanel: () => apply("open"),
            closePanel: () => apply("closed"),
            togglePanel: () => apply(panel === "open" ? "closed" : "open"),
        }),
        [apply, drawer, panel, panelOpen, tab],
    );

    const panelRef = useCallback((node: HTMLDivElement | null) => {
        setPanelTarget(node);
    }, []);

    const classNames = [
        "poph-inbox-workspace",
        panelOpen ? "poph-inbox-workspace--panel-open" : "poph-inbox-workspace--panel-closed",
        drawer ? "poph-inbox-workspace--drawer" : "",
        stacked ? "poph-inbox-workspace--stacked" : "",
    ]
        .filter((value) => value !== "")
        .join(" ");

    return (
        <InboxPanelContext.Provider value={context}>
            <InboxPanelSlotContext.Provider value={panelTarget}>
                <div
                    className={classNames}
                    data-layout={stacked ? "stacked" : "columns"}
                    data-panel={panelOpen ? "open" : "closed"}
                    data-has-conversation={hasConversation ? "true" : "false"}
                >
                    <aside
                        className="poph-inbox-workspace__list"
                        data-region="list"
                        aria-label={t("inbox.workspaceListRegion")}
                    >
                        <InboxList />
                    </aside>

                    <section
                        className="poph-inbox-workspace__centre"
                        data-region="conversation"
                        aria-label={t("inbox.workspaceConversationRegion")}
                    >
                        <Outlet />
                    </section>

                    {panelOpen && drawer && (
                        <button
                            type="button"
                            className="poph-inbox-workspace__backdrop"
                            aria-label={t("inbox.closeDetailsPanel")}
                            onClick={context.closePanel}
                        />
                    )}

                    <aside
                        id="poph-inbox-panel"
                        ref={panelRef}
                        className="poph-inbox-workspace__panel"
                        data-region="panel"
                        aria-label={t("inbox.workspacePanelRegion")}
                        hidden={!panelOpen}
                    />
                </div>
            </InboxPanelSlotContext.Provider>
        </InboxPanelContext.Provider>
    );
}
