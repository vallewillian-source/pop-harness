import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { useLocation, useNavigate } from "react-router-dom";
import {
    IconBuilding,
    SofaBanner,
    SofaModal,
    SofaStatusIndicator,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { useSession } from "../../session/Session";
import { consumeOrgNotice, type OrgSwitchErrorKind } from "../../session/organization";
import { ConsoleModeProvider } from "./mode";
import { homeCounts, useHomeData } from "./homeData";
import { AppSidebarRail } from "./AppSidebarRail";
import { ORG_EVENT_ASSIGNMENT_CHANGED, ORG_EVENT_CONVERSATION_UPDATED, ORG_EVENT_MESSAGE_CREATED, ORG_EVENT_READ_UPDATED } from "../../api/events";
import {
    loadDepartmentCounts,
    loadUnreadConversationCount,
    loadUnreadMineConversationCount,
    loadUnreadPersonalConversationCount,
    type DepartmentCount,
} from "../../api/inbox";
import { listInternalConversations } from "../../api/internalChat";
import {
    listMyDepartmentInvites,
    type DepartmentInvite,
} from "../../api/departmentInvites";
import { listStructure, type Department } from "../../api/structure";
import { ModalStructure } from "../ModalStructure";
import { DepartmentInviteModal } from "./DepartmentInviteModal";
import type { ShellNavDepartment } from "./nav";
import { AccountMenu } from "./AccountMenu";
import { GlobalSearch } from "./GlobalSearch";
import { ModeChip } from "./ModeChip";
import { IconMenu } from "./icons";
import { useHealth } from "../health";
import { useOrgEvents } from "../../hooks/useOrgEvents";
import { useConsoleNotifications } from "../../notifications/useConsoleNotifications";
import { setUnreadMineCount } from "../../ui/documentTitle";
import { LegacyShell } from "../Shell";
import { BrandMark } from "../../ui/BrandMark";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { AffordanceProvider, AffordanceRegistry, PauseController } from "../../assistant";
import { AssistantPanel, routeIdForPath, scopeForPath } from "../assistant/AssistantPanel";
import { AssistantDockContext, type AssistantDock } from "./assistantDock";
import { FocusModeProvider } from "./focusMode";
import { PopFlowProvider } from "../../extensions/popFlow";
import { ModuleProvider } from "../../extensions/modules/ModuleProvider";
import { createOpenCase } from "../../extensions/modules/openCase";
import { createAssistantAsk } from "../../extensions/modules/assistantAsk";
import "../../styles/app-shell.css";
import "../../styles/app-topbar.css";

function inboxPath(orgId: string): string {
    return `/orgs/${encodeURIComponent(orgId)}/inbox`;
}

function onInboxRoute(pathname: string, orgId: string): boolean {
    const target = inboxPath(orgId);
    return pathname === target || pathname.startsWith(`${target}/`);
}

function switchErrorKey(kind: OrgSwitchErrorKind): TranslationKey {
    if (kind === "already-switching") return "navigation.orgSwitchInProgress";
    if (kind === "not-a-member") return "navigation.orgSwitchNotMember";
    if (kind === "org-not-mapped") return "navigation.orgSwitchNotMapped";
    return "navigation.orgSwitchFailed";
}

function shortcutsHandler(open: () => void): () => void {
    const onPress = (event: KeyboardEvent) => {
        const target = event.target as HTMLElement | null;
        const typing =
            target instanceof HTMLInputElement ||
            target instanceof HTMLTextAreaElement ||
            target instanceof HTMLSelectElement ||
            target?.isContentEditable === true;
        if (event.key === "?" && !typing) {
            event.preventDefault();
            open();
        }
    };
    window.addEventListener("keydown", onPress);
    return () => window.removeEventListener("keydown", onPress);
}

function ShortcutsDialog({ open, onOpenChange }: { open: boolean; onOpenChange: (open: boolean) => void }) {
    const { translate } = useI18n();
    return (
        <SofaModal
            open={open}
            onOpenChange={onOpenChange}
            title={translate("shell.shortcutsTitle")}
            description={translate("shell.shortcutsDescription")}
            closeLabel={translate("shell.shortcutsClose")}
        >
            <div>
                <div className="poph-shortcut">
                    <span>{translate("shell.shortcutNavigate")}</span>
                    <kbd>Tab</kbd> <kbd>Shift+Tab</kbd>
                </div>
                <div className="poph-shortcut">
                    <span>{translate("shell.shortcutActivate")}</span>
                    <kbd>Enter</kbd> <kbd>{translate("shell.shortcutSpaceKey")}</kbd>
                </div>
                <div className="poph-shortcut">
                    <span>{translate("shell.shortcutClose")}</span>
                    <kbd>Esc</kbd>
                </div>
                <div className="poph-shortcut">
                    <span>{translate("shell.shortcutOpen")}</span>
                    <kbd>?</kbd>
                </div>
            </div>
        </SofaModal>
    );
}

function AppShell({ orgId, children }: { orgId: string; children: ReactNode }) {
    const navigate = useNavigate();
    const openCase = useMemo(() => createOpenCase(orgId, navigate), [navigate, orgId]);
    const assistantAsk = useMemo(() => createAssistantAsk(orgId), [orgId]);
    const { session } = useSession();
    const { data } = useHomeData(orgId);
    const events = useOrgEvents(orgId, {
        actorId: session?.user?.id ?? null,
        loadUnread: false,
    });
    const [shortcuts, setShortcuts] = useState(false);
    const [navOpen, setNavOpen] = useState(false);
    const [assistantOpen, setAssistantOpen] = useState(false);
    const closeAssistant = useCallback(() => setAssistantOpen(false), []);
    const showAssistant = useCallback(() => setAssistantOpen(true), []);
    const assistantDock = useMemo<AssistantDock>(
        () => ({ open: assistantOpen, close: closeAssistant, show: showAssistant }),
        [assistantOpen, closeAssistant, showAssistant],
    );
    const assistantRegistry = useRef(new AffordanceRegistry()).current;
    const assistantPause = useRef(new PauseController()).current;
    const menuButton = useRef<HTMLButtonElement>(null);
    const { translate } = useI18n();
    const { pathname } = useLocation();
    useConsoleNotifications(orgId, session?.user?.id ?? null, events.events);
    const [departments, setDepartments] = useState<Department[]>([]);
    const [departmentCounts, setDepartmentCounts] = useState<
        Record<string, DepartmentCount>
    >({});
    const [unreadConversations, setUnreadConversations] = useState(0);
    const [unreadInternalConversations, setUnreadInternalConversations] = useState(0);
    const [invites, setInvites] = useState<DepartmentInvite[]>([]);
    const [activeInvite, setActiveInvite] = useState<DepartmentInvite | null>(null);
    const [creatingDepartment, setCreatingDepartment] = useState(false);
    const [orgFeedback, setOrgFeedback] = useState<{
        tone: "warn" | "danger";
        message: string;
    } | null>(null);
    const previousPath = useRef<string | null>(null);
    const countsRequest = useRef(0);
    const unreadRequest = useRef(0);
    const unreadMineRequest = useRef(0);
    const unreadInternalRequest = useRef(0);
    const processedEvent = useRef(0);
    const refreshTimer = useRef<number | undefined>(undefined);

    const loadDepartments = useCallback(() => {
        listStructure("department", orgId)
            .then((items) => {
                setDepartments(items.filter((item) => item.status !== "archived"));
            })
            .catch(() => setDepartments([]));
    }, [orgId]);

    const refreshInvites = useCallback(() => {
        listMyDepartmentInvites(orgId)
            .then((items) => setInvites(items))
            .catch(() => setInvites([]));
    }, [orgId]);

    const refreshDepartmentCounts = useCallback(() => {
        const request = countsRequest.current + 1;
        countsRequest.current = request;
        loadDepartmentCounts(orgId)
            .then((counts) => {
                if (countsRequest.current !== request) return;
                const next: Record<string, DepartmentCount> = {};
                for (const count of counts) {
                    next[count.department_id] = count;
                }
                setDepartmentCounts(next);
            })
            .catch(() => undefined);
    }, [orgId]);

    const refreshUnreadConversations = useCallback(() => {
        const request = unreadRequest.current + 1;
        unreadRequest.current = request;
        loadUnreadConversationCount(orgId)
            .then((count) => {
                if (unreadRequest.current !== request) return;
                setUnreadConversations(count);
            })
            .catch(() => undefined);
    }, [orgId]);

    const refreshUnreadMineConversations = useCallback(() => {
        const request = unreadMineRequest.current + 1;
        unreadMineRequest.current = request;
        loadUnreadMineConversationCount(orgId)
            .then((count) => {
                if (unreadMineRequest.current !== request) return;
                setUnreadMineCount(count);
            })
            .catch(() => undefined);
    }, [orgId]);

    const refreshUnreadInternalConversations = useCallback(() => {
        const request = unreadInternalRequest.current + 1;
        unreadInternalRequest.current = request;
        Promise.all([
            loadUnreadPersonalConversationCount(orgId).catch(() => 0),
            listInternalConversations(orgId)
                .then((page) =>
                    page.items.reduce((sum, item) => sum + (item.unread ?? 0), 0),
                )
                .catch(() => 0),
        ]).then(([personal, internal]) => {
            if (unreadInternalRequest.current !== request) return;
            setUnreadInternalConversations(personal + internal);
        });
    }, [orgId]);

    const refreshDepartments = useCallback(() => {
        loadDepartments();
        refreshDepartmentCounts();
        refreshInvites();
    }, [loadDepartments, refreshDepartmentCounts, refreshInvites]);

    useEffect(() => {
        setDepartments([]);
        setDepartmentCounts({});
        setUnreadConversations(0);
        setUnreadInternalConversations(0);
        setUnreadMineCount(0);
        setInvites([]);
        setActiveInvite(null);
        setCreatingDepartment(false);
        processedEvent.current = 0;
    }, [orgId]);

    useEffect(
        () => () => {
            setUnreadMineCount(0);
        },
        [],
    );

    useEffect(() => {
        setOrgFeedback(null);
    }, [orgId]);

    useEffect(() => {
        const reason = consumeOrgNotice();
        if (reason === null) return;
        const noticeOrgName =
            session?.orgs.find((item) => item.id === orgId)?.name ?? "";
        setOrgFeedback({
            tone: "warn",
            message: translate(
                reason === "access-ended"
                    ? "navigation.orgNoticeAccessEnded"
                    : "navigation.orgNoticeSwitchFailed",
                { name: noticeOrgName },
            ),
        });
    }, []);

    const handleOrgSwitchError = useCallback(
        (kind: OrgSwitchErrorKind) => {
            setOrgFeedback({ tone: "danger", message: translate(switchErrorKey(kind)) });
        },
        [translate],
    );

    useEffect(() => {
        loadDepartments();
    }, [loadDepartments]);

    useEffect(() => {
        refreshInvites();
    }, [refreshInvites]);

    useEffect(() => {
        refreshDepartmentCounts();
        refreshUnreadConversations();
        refreshUnreadMineConversations();
        refreshUnreadInternalConversations();
    }, [
        refreshDepartmentCounts,
        refreshUnreadConversations,
        refreshUnreadMineConversations,
        refreshUnreadInternalConversations,
    ]);

    useEffect(() => {
        const previous = previousPath.current;
        previousPath.current = pathname;
        if (previous === null) return;
        if (onInboxRoute(pathname, orgId) && !onInboxRoute(previous, orgId)) {
            refreshDepartmentCounts();
            refreshUnreadConversations();
            refreshUnreadMineConversations();
            refreshUnreadInternalConversations();
        }
    }, [
        pathname,
        orgId,
        refreshDepartmentCounts,
        refreshUnreadConversations,
        refreshUnreadMineConversations,
        refreshUnreadInternalConversations,
    ]);

    const eventsSnapshot = events.events;
    useEffect(() => {
        const fresh = eventsSnapshot.filter((event) => event.id > processedEvent.current);
        if (fresh.length === 0) return;
        processedEvent.current = fresh[fresh.length - 1]?.id ?? processedEvent.current;
        const relevant = fresh.some(
            (event) =>
                event.kind === ORG_EVENT_MESSAGE_CREATED ||
                event.kind === ORG_EVENT_READ_UPDATED ||
                event.kind === ORG_EVENT_ASSIGNMENT_CHANGED ||
                event.kind === ORG_EVENT_CONVERSATION_UPDATED,
        );
        if (!relevant) return;
        if (refreshTimer.current !== undefined) globalThis.clearTimeout(refreshTimer.current);
        refreshTimer.current = globalThis.setTimeout(() => {
            refreshDepartmentCounts();
            refreshUnreadConversations();
            refreshUnreadMineConversations();
            refreshUnreadInternalConversations();
        }, 200);
    }, [
        eventsSnapshot,
        refreshDepartmentCounts,
        refreshUnreadConversations,
        refreshUnreadMineConversations,
        refreshUnreadInternalConversations,
    ]);
    useEffect(
        () => () => {
            if (refreshTimer.current !== undefined) globalThis.clearTimeout(refreshTimer.current);
        },
        [],
    );
    const openGeneration = events.openGeneration;
    useEffect(() => {
        if (!openGeneration || openGeneration <= 1) return;
        refreshDepartmentCounts();
        refreshUnreadConversations();
        refreshUnreadMineConversations();
        refreshUnreadInternalConversations();
    }, [
        openGeneration,
        refreshDepartmentCounts,
        refreshUnreadConversations,
        refreshUnreadMineConversations,
        refreshUnreadInternalConversations,
    ]);

    const sidebarDepartments = useMemo<ShellNavDepartment[]>(() => {
        const names = new Map(
            departments.map((department) => [department.id, department.name]),
        );
        const invitesByDepartment = new Map(
            invites.map((invite) => [invite.department_id, invite]),
        );
        const ids = new Set<string>([
            ...departments.map((department) => department.id),
            ...Object.keys(departmentCounts),
            ...invitesByDepartment.keys(),
        ]);
        const rows: ShellNavDepartment[] = [];
        for (const id of ids) {
            const counters = departmentCounts[id];
            const invite = invitesByDepartment.get(id);
            rows.push({
                id,
                name: names.get(id) ?? invite?.department_name ?? "",
                open: counters?.open ?? 0,
                unread: counters?.unread ?? 0,
                waiting: counters?.waiting ?? 0,
                activity: counters?.activity ?? false,
                inviteId: invite?.id,
            });
        }
        return rows.sort((left, right) => left.name.localeCompare(right.name));
    }, [departments, departmentCounts, invites]);

    useEffect(() => {
        setNavOpen(false);
    }, [pathname]);
    const org = session?.orgs.find((item) => item.id === orgId) ?? data?.org ?? null;
    const orgName = org?.name ?? "";
    const counts = homeCounts(data);
    const openShortcuts = () => setShortcuts(true);
    const routeId = routeIdForPath(pathname);
    const scope = scopeForPath(pathname);

    useEffect(() => shortcutsHandler(openShortcuts), []);

    useEffect(() => {
        if (!navOpen) return;
        const onPress = (event: KeyboardEvent) => {
            if (event.key !== "Escape") return;
            event.preventDefault();
            setNavOpen(false);
            menuButton.current?.focus();
        };
        window.addEventListener("keydown", onPress);
        return () => window.removeEventListener("keydown", onPress);
    }, [navOpen]);

    const closeNav = () => {
        setNavOpen(false);
        menuButton.current?.focus();
    };

    return (
        <ModuleProvider orgId={orgId} openCase={openCase} assistantAsk={assistantAsk}>
        <PopFlowProvider orgId={orgId}>
            <AffordanceProvider registry={assistantRegistry} pause={assistantPause}>
                <AssistantDockContext.Provider value={assistantDock}>
                    <div className="poph-app">
                <div className="poph-app__mobilebar">
                    <button
                        ref={menuButton}
                        type="button"
                        className="poph-app__menu"
                        aria-label={translate("shell.openNavigation")}
                        aria-expanded={navOpen}
                        onClick={() => setNavOpen(true)}
                    >
                        <IconMenu size={18} aria-hidden="true" />
                    </button>
                    <span className="poph-app__mobilebar-org">{orgName}</span>
                </div>
                <div className={`poph-app__body ${navOpen ? "poph-app__body--nav-open" : ""}`}>
                    <AppSidebarRail
                        orgId={orgId}
                        counts={counts}
                        unreadCount={unreadConversations}
                        internalUnreadCount={unreadInternalConversations}
                        departments={sidebarDepartments}
                        onOpenShortcuts={openShortcuts}
                        assistantOpen={assistantOpen}
                        onToggleAssistant={() => setAssistantOpen((value) => !value)}
                        onOpenInvite={(inviteId) =>
                            setActiveInvite(
                                invites.find((invite) => invite.id === inviteId) ?? null,
                            )
                        }
                        onCreateDepartment={() => setCreatingDepartment(true)}
                        search={
                            <GlobalSearch
                                orgs={session?.orgs ?? []}
                                orgId={orgId}
                                variant="panel"
                            />
                        }
                        onOrgSwitchError={handleOrgSwitchError}
                    />
                    {navOpen && (
                        <button
                            type="button"
                            className="poph-app__nav-backdrop"
                            aria-label={translate("common.closeNavigation")}
                            onClick={closeNav}
                        />
                    )}
                    <main className="poph-app__main">
                        <div className="poph-app__content">
                            {orgFeedback !== null && (
                                <SofaBanner
                                    className="poph-app__org-feedback"
                                    tone={orgFeedback.tone}
                                    dismissLabel={translate("navigation.orgFeedbackClose")}
                                    onDismiss={() => setOrgFeedback(null)}
                                >
                                    {orgFeedback.message}
                                </SofaBanner>
                            )}
                            {children}
                        </div>
                    </main>
                    {assistantOpen && (
                        <aside className="poph-app__assistant" aria-label={translate("assistant.panelLabel")}>
                            <AssistantPanel
                                orgId={orgId}
                                routeId={routeId}
                                scope={scope}
                                registry={assistantRegistry}
                                pause={assistantPause}
                                onClose={() => setAssistantOpen(false)}
                            />
                        </aside>
                    )}
                </div>
            </div>
            </AssistantDockContext.Provider>
            <ShortcutsDialog open={shortcuts} onOpenChange={setShortcuts} />
            <DepartmentInviteModal
                org={orgId}
                invite={activeInvite}
                open={activeInvite !== null}
                onOpenChange={(open) => {
                    if (!open) setActiveInvite(null);
                }}
                onResolved={() => {
                    setActiveInvite(null);
                    refreshDepartments();
                }}
            />
            <ModalStructure
                kind="department"
                org={orgId}
                opened={creatingDepartment}
                registration={null}
                onClose={() => setCreatingDepartment(false)}
                onSave={() => {
                    setCreatingDepartment(false);
                    refreshDepartments();
                }}
            />
        </AffordanceProvider>
        </PopFlowProvider>
        </ModuleProvider>
    );
}

function GlobalShell({ children }: { children: ReactNode }) {
    const { session } = useSession();
    const { health, disconnected, degraded } = useHealth();
    const { translate } = useI18n();
    const ui = useUiConfig();
    const [shortcuts, setShortcuts] = useState(false);
    const openShortcuts = () => setShortcuts(true);
    const fallbackOrg = session?.orgs[0]?.id ?? "";

    useEffect(() => shortcutsHandler(openShortcuts), []);

    const tone = disconnected ? "danger" : degraded ? "attention" : health ? "success" : "muted";
    const label = disconnected
        ? translate("shell.globalStatusOffline")
        : degraded
          ? translate("shell.globalStatusAttention")
          : translate("shell.globalStatusOk");

    return (
        <>
            <div className="poph-app poph-app--global">
                <header className="poph-topbar-shell poph-topbar-app poph-topbar-app--global">
                    <div className="poph-topbar-app__brand">
                        <BrandMark
                            className="poph-topbar-app__mark"
                            name={ui.product_name}
                            logoUrl={ui.logo_url}
                            showMonogram={false}
                        />
                        <span className="poph-topbar-app__divider" aria-hidden="true" />
                        <span className="poph-topbar-app__org">
                            <IconBuilding size={14} />
                            <span className="poph-topbar-app__org-name">
                                {translate("companies.pageTitle")}
                            </span>
                        </span>
                    </div>
                    <div className="poph-topbar-app__actions">
                        <SofaStatusIndicator tone={tone} className="poph-topbar-app__status">
                            {label}
                        </SofaStatusIndicator>
                        <ModeChip />
                        <AccountMenu
                            orgId={fallbackOrg}
                            orgName=""
                            onOpenShortcuts={openShortcuts}
                            global
                        />
                    </div>
                </header>
                <main className="poph-app__main poph-app__main--global">
                    <div className="poph-app__content">
                        {children}
                    </div>
                </main>
            </div>
            <ShortcutsDialog open={shortcuts} onOpenChange={setShortcuts} />
        </>
    );
}

export function Shell({ children }: { children: ReactNode }) {
    const { pathname } = useLocation();
    const parts = pathname.split("/").filter(Boolean);
    const orgId = parts[0] === "orgs" ? (parts[1] ?? "") : "";
    const globalRoute =
        pathname === "/orgs" || pathname === "/orgs/" || pathname === "/empresas";

    return (
        <FocusModeProvider>
            <ConsoleModeProvider>
                {globalRoute ? (
                    <GlobalShell>{children}</GlobalShell>
                ) : orgId === "" ? (
                    <LegacyShell>{children}</LegacyShell>
                ) : (
                    <AppShell orgId={orgId}>{children}</AppShell>
                )}
            </ConsoleModeProvider>
        </FocusModeProvider>
    );
}
