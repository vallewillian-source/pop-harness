import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useState,
    type ReactNode,
} from "react";
import { createPortal } from "react-dom";
import { Outlet, useMatch } from "react-router-dom";
import { SofaIconButton, type SofaIconProps } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { InboxList } from "./InboxList";
import "../../styles/inbox-workspace.css";

export const INBOX_PANEL_STORAGE_KEY = "poph-console.inbox-panel";

type InboxPanelState = "open" | "closed";

type InboxPanelContextValue = {
    open: boolean;
    drawer: boolean;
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

function matches(query: string): boolean {
    if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
        return false;
    }
    return window.matchMedia(query).matches;
}

function useMediaQuery(query: string): boolean {
    const [value, setValue] = useState(() => matches(query));

    useEffect(() => {
        if (typeof window === "undefined" || typeof window.matchMedia !== "function") {
            return;
        }
        const list = window.matchMedia(query);
        const update = () => setValue(list.matches);
        update();
        list.addEventListener?.("change", update);
        return () => list.removeEventListener?.("change", update);
    }, [query]);

    return value;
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

/**
 * Renders the right panel into the panel column owned by InboxWorkspace. Outside
 * the workspace it falls back to the inline placement, so the conversation can
 * still be rendered on its own (and in its existing tests).
 */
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

/**
 * Button slot for the panel toggle. The workspace renders it over the centre
 * column; the conversation header (CR-04) can render the same component in its
 * own actions without knowing how the state is persisted.
 */
export function InboxPanelToggle({ className }: { className?: string }) {
    const { translate: t } = useI18n();
    const { open, togglePanel } = useInboxPanel();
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
    const [panelTarget, setPanelTarget] = useState<HTMLDivElement | null>(null);
    const drawer = useMediaQuery("(max-width: 1200px)");
    const stacked = useMediaQuery("(max-width: 768px)");

    const conversationMatch = useMatch("/orgs/:orgId/inbox/:conversationId");
    const internalMatch = useMatch("/orgs/:orgId/inbox/internal/*");
    const indexMatch = useMatch("/orgs/:orgId/inbox");
    const selected = conversationMatch !== null && internalMatch === null;
    const hasConversation = indexMatch === null;
    const panelOpen = panel === "open" && selected;

    const apply = useCallback((next: InboxPanelState) => {
        setPanel(next);
        persistPanel(next);
    }, []);

    const context = useMemo<InboxPanelContextValue>(
        () => ({
            open: panelOpen,
            drawer,
            openPanel: () => apply("open"),
            closePanel: () => apply("closed"),
            togglePanel: () => apply(panel === "open" ? "closed" : "open"),
        }),
        [apply, drawer, panel, panelOpen],
    );

    const panelRef = useCallback((node: HTMLDivElement | null) => {
        setPanelTarget(node);
    }, []);

    const classes = [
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
                    className={classes}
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
                        {selected && (
                            <InboxPanelToggle className="poph-inbox-workspace__panel-toggle" />
                        )}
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
