import { useEffect, useState, type ReactNode } from "react";
import { useLocation } from "react-router-dom";
import { SofaModal } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { ConsoleModeProvider } from "./mode";
import { homeCounts, useHomeData } from "./homeData";
import { AppTopbar } from "./AppTopbar";
import { AppSidebarRail } from "./AppSidebarRail";
import { AppFooter } from "./AppFooter";
import { LegacyShell } from "../Shell";
import "../../styles/app-shell.css";

function shortcutsHandler(open: () => void): () => void {
    const onPress = (evento: KeyboardEvent) => {
        const target = evento.target as HTMLElement | null;
        const typing =
            target instanceof HTMLInputElement ||
            target instanceof HTMLTextAreaElement ||
            target instanceof HTMLSelectElement ||
            target?.isContentEditable === true;
        if (evento.key === "?" && !typing) {
            evento.preventDefault();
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
    const { session } = useSession();
    const { data, updatedAt } = useHomeData(orgId);
    const [shortcuts, setShortcuts] = useState(false);
    const [navOpen, setNavOpen] = useState(false);
    const { pathname } = useLocation();

    useEffect(() => {
        setNavOpen(false);
    }, [pathname]);
    const org = session?.orgs.find((item) => item.id === orgId) ?? data?.org ?? null;
    const counts = homeCounts(data);
    const openShortcuts = () => setShortcuts(true);

    useEffect(() => shortcutsHandler(openShortcuts), []);

    return (
        <>
            <div className="poph-app">
                <AppTopbar
                    orgs={session?.orgs ?? []}
                    orgId={orgId}
                    orgName={org?.name ?? ""}
                    onOpenShortcuts={openShortcuts}
                    onOpenNav={() => setNavOpen(true)}
                />
                <div className={`poph-app__body ${navOpen ? "poph-app__body--nav-open" : ""}`}>
                    <AppSidebarRail orgId={orgId} counts={counts} onOpenShortcuts={openShortcuts} />
                    {navOpen && (
                        <button
                            type="button"
                            className="poph-app__nav-backdrop"
                            aria-label="Fechar navegação"
                            onClick={() => setNavOpen(false)}
                        />
                    )}
                    <main className="poph-app__main">
                        <div className="poph-app__content">
                            {children}
                            <AppFooter updatedAt={updatedAt} />
                        </div>
                    </main>
                </div>
            </div>
            <ShortcutsDialog open={shortcuts} onOpenChange={setShortcuts} />
        </>
    );
}

export function Shell({ children }: { children: ReactNode }) {
    const { pathname } = useLocation();
    const parts = pathname.split("/").filter(Boolean);
    const orgId = parts[0] === "orgs" ? (parts[1] ?? "") : "";

    return (
        <ConsoleModeProvider>
            {orgId === "" ? <LegacyShell>{children}</LegacyShell> : <AppShell orgId={orgId}>{children}</AppShell>}
        </ConsoleModeProvider>
    );
}
