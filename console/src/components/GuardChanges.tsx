
import {
    createContext,
    useCallback,
    useContext,
    useEffect,
    useMemo,
    useRef,
    useState,
    type ReactNode,
} from "react";
import { useNavigate } from "react-router-dom";
import { SofaButton, SofaModal } from "@sofacoding/sofa-ui";
import { useI18n } from "../i18n";

export type RecordGuard = {
    dirty: boolean;
    save: () => Promise<boolean>;
};

type Pending =
    | { kind: "navigate"; to: string }
    | { kind: "action"; run: () => void | Promise<void> };

type Context = {
    register: (registration: RecordGuard | null) => void;
    tryNavigate: (to: string) => boolean;
    tryRun: (action: () => void | Promise<void>) => boolean;
};

const GuardContext = createContext<Context | null>(null);

export function useGuardChanges(): Context {
    const context = useContext(GuardContext);
    if (!context) {
        throw new Error("useGuardaDeAlteracoes exige GuardaAlteracoesProvider");
    }
    return context;
}

function targetLink(event: MouseEvent): string | null {
    if (event.defaultPrevented || event.button !== 0) return null;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return null;

    const target = event.target as HTMLElement | null;
    const link = target?.closest?.("a[href]") as HTMLAnchorElement | null;
    if (!link || link.target === "_blank" || link.hasAttribute("download")) return null;

    let url: URL;
    try {
        url = new URL(link.href, window.location.origin);
    } catch {
        return null;
    }
    if (url.origin !== window.location.origin) return null;

    const current = `${window.location.pathname}${window.location.search}`;
    const destination = `${url.pathname}${url.search}`;
    if (destination === current) return null;
    return `${destination}${url.hash}`;
}

export function GuardChangesProvider({ children }: { children: ReactNode }) {
    const { translate } = useI18n();
    const navigate = useNavigate();
    const registration = useRef<RecordGuard | null>(null);
    const [pending, setPending] = useState<Pending | null>(null);
    const [saving, setSaving] = useState(false);

    const register = useCallback((fresh: RecordGuard | null) => {
        registration.current = fresh;
    }, []);

    const dirty = pending === null ? (registration.current?.dirty ?? false) : true;

    useEffect(() => {
        const onExit = (event: BeforeUnloadEvent) => {
            if (!registration.current?.dirty) return;
            event.preventDefault();
            event.returnValue = "";
        };
        window.addEventListener("beforeunload", onExit);
        return () => window.removeEventListener("beforeunload", onExit);
    }, []);

    useEffect(() => {
        const onClick = (event: MouseEvent) => {
            if (!registration.current?.dirty) return;
            const to = targetLink(event);
            if (!to) return;
            event.preventDefault();
            event.stopPropagation();
            setPending({ kind: "navigate", to });
        };
        document.addEventListener("click", onClick, true);
        return () => document.removeEventListener("click", onClick, true);
    }, []);

    const tryNavigate = useCallback(
        (to: string) => {
            if (registration.current?.dirty) {
                setPending({ kind: "navigate", to });
                return false;
            }
            navigate(to);
            return true;
        },
        [navigate],
    );

    const tryRun = useCallback((action: () => void | Promise<void>) => {
        if (registration.current?.dirty) {
            setPending({ kind: "action", run: action });
            return false;
        }
        void action();
        return true;
    }, []);

    const value = useMemo(
        () => ({ register, tryNavigate, tryRun }),
        [register, tryNavigate, tryRun],
    );

    async function runPending(next: Pending) {
        if (next.kind === "navigate") {
            navigate(next.to);
            return;
        }
        await next.run();
    }

    async function saveExit() {
        const next = pending;
        if (!next || !registration.current) return;
        setSaving(true);
        try {
            const canExit = await registration.current.save();
            if (!canExit) {
                setPending(null);
                return;
            }
            registration.current = null;
            setPending(null);
            await runPending(next);
        } finally {
            setSaving(false);
        }
    }

    return (
        <GuardContext.Provider value={value}>
            {children}
            <SofaModal
                open={pending !== null}
                onOpenChange={(isOpen) => {
                    if (!isOpen && !saving) setPending(null);
                }}
                title={translate("shell.unsavedTitle")}
                description={
                    dirty
                        ? translate("shell.unsavedDirtyDescription")
                        : translate("shell.unsavedPendingDescription")
                }
                closeLabel={translate("shell.unsavedClose")}
                size="sm"
                id="poph-alteracoes-nao-salvas"
                footer={
                    <>
                        <SofaButton variant="secondary" disabled={saving} onClick={() => setPending(null)}>
                            {translate("common.cancel")}
                        </SofaButton>
                        <SofaButton
                            variant="danger"
                            disabled={saving}
                            onClick={() => {
                                const next = pending;
                                registration.current = null;
                                setPending(null);
                                if (next) void runPending(next);
                            }}
                        >
                            {translate("shell.unsavedDiscard")}
                        </SofaButton>
                        <SofaButton
                            variant="primary"
                            loading={saving}
                            onClick={() => void saveExit()}
                        >
                            {translate("shell.unsavedSaveAndLeave")}
                        </SofaButton>
                    </>
                }
            >
                <p style={{ margin: 0, color: "var(--pop-text-secondary)" }}>
                    {translate("shell.unsavedBody")}
                </p>
            </SofaModal>
        </GuardContext.Provider>
    );
}
