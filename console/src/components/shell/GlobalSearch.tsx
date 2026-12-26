import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { createPortal } from "react-dom";
import { useLocation } from "react-router-dom";
import { IconSearch } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { useModules } from "../../extensions/modules/ModuleProvider";
import { usePopFlow } from "../../extensions/popFlow";
import { useGuardChanges } from "../GuardChanges";
import { ITEMS_COCKPIT_AGENT } from "../navigation";
import {
    GROUPS_SEARCH,
    SEARCH_GROUP_KEYS,
    pophCommands,
    searchEverything,
    type OptionSearch,
    type ScreenSearchable,
} from "../search";
import {
    allowedShellNav,
    moduleNavItems,
    popFlowNavItem,
    SHELL_NAV,
    SHELL_NAV_ADVANCED,
    type ShellNavId,
    type ShellNavItem,
} from "./nav";
import { useConsoleMode } from "./mode";
import { textShortcut } from "../../ui/shortcut";
import "../../styles/search.css";

export type GlobalSearchProps = {
    orgs: { id: string; name: string; slug?: string }[];
    orgId: string;
    variant?: "topbar" | "panel";
};

const DURATION_NOTICE_MS = 3000;

const NAV_KEYWORDS: Record<ShellNavId, string[]> = {
    home: ["home", "start", "overview"],
    inbox: ["inbox", "conversations", "service", "queue", "unread"],
    internal: ["internal", "team", "chat", "colleagues"],
    assistant: ["assistant", "bot", "pop"],
    assistants: ["agents", "assistants"],
    knowledge: ["knowledge", "base", "passages"],
    channels: ["whatsapp", "channels", "channel", "site", "connect"],
    contacts: ["contacts", "address book", "people", "phone", "whatsapp"],
    catalog: ["catalog", "products", "categories"],
    departments: ["departments", "team", "service"],
    users: ["users", "team", "people", "roles"],
    company: ["company", "data", "access", "backup", "keys"],
    help: ["help", "glossary", "shortcuts"],
    diagnostics: ["diagnostics", "operation", "health", "plugins"],
    flows: ["pop flow", "flows", "editor", "authoring"],
};

function agentFromPath(pathname: string): string | null {
    const parts = pathname.split("/").filter(Boolean);
    if (parts[0] !== "orgs" || parts[2] !== "agents") return null;
    return parts[3] ?? null;
}

function isTyping(target: EventTarget | null): boolean {
    if (!(target instanceof HTMLElement)) return false;
    return (
        target instanceof HTMLInputElement ||
        target instanceof HTMLTextAreaElement ||
        target instanceof HTMLSelectElement ||
        target.isContentEditable
    );
}

function focusableWithin(root: HTMLElement): HTMLElement[] {
    const selector =
        'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
    return Array.from(root.querySelectorAll<HTMLElement>(selector)).filter(
        (element) => element.getAttribute("aria-hidden") !== "true",
    );
}

function screensFor(
    orgId: string,
    agentId: string | null,
    advanced: boolean,
    admin: boolean,
    popAuth: boolean,
    translate: ReturnType<typeof useI18n>["translate"],
    extras: readonly ShellNavItem[],
): ScreenSearchable[] {
    const base = advanced ? [...SHELL_NAV, ...SHELL_NAV_ADVANCED] : [...SHELL_NAV];
    const items = allowedShellNav([...base, ...extras], admin, popAuth);
    const screens: ScreenSearchable[] = items
        .filter((item) => item.toggle === undefined)
        .map((item) => ({
            label:
                item.labelKey === undefined
                    ? (item.label ?? "")
                    : translate(item.labelKey),
            path: item.route(orgId),
            keywords: NAV_KEYWORDS[item.id],
        }));
    if (agentId === null) return screens;
    for (const item of ITEMS_COCKPIT_AGENT) {
        if (item.state !== "active") continue;
        const path = item.route({ orgId, agentId, totalOrgs: null, totalAgents: null });
        if (path !== null) screens.push({ label: item.caption, path });
    }
    return screens;
}

export function GlobalSearch({ orgs, orgId, variant = "topbar" }: GlobalSearchProps) {
    const { translate, locale } = useI18n();
    const { pathname } = useLocation();
    const guard = useGuardChanges();
    const { advanced } = useConsoleMode();
    const { session, canAdmin } = useSession();
    const ui = useUiConfig();
    const popFlow = usePopFlow();
    const modules = useModules();
    const trigger = useRef<HTMLInputElement>(null);
    const paletteField = useRef<HTMLInputElement>(null);
    const panel = useRef<HTMLDivElement>(null);
    const suppressTriggerOpen = useRef(false);
    const idBase = useId();
    const [term, setTerm] = useState("");
    const [open, setOpen] = useState(false);
    const [index, setIndex] = useState(0);
    const [notice, setNotice] = useState("");
    const screens = screensFor(
        orgId,
        agentFromPath(pathname),
        advanced,
        canAdmin,
        ui.pop_auth && session?.kind === "human",
        translate,
        [
            ...(popFlow.available ? [popFlowNavItem(ui, locale)] : []),
            ...moduleNavItems(ui.modules, modules.discoveries, locale),
        ],
    );
    const options: OptionSearch[] = searchEverything(
        term,
        orgs.map((org) => ({ id: org.id, name: org.name, slug: org.slug ?? "" })),
        screens,
        advanced ? pophCommands() : [],
    );
    const showList = open && term.trim() !== "";
    const indexActive = options.length === 0 ? -1 : Math.min(index, options.length - 1);
    const idTrigger = `${idBase}-trigger`;
    const idPalette = `${idBase}-palette`;
    const idPaletteField = `${idBase}-palette-field`;
    const idList = `${idBase}-list`;
    const idOption = (position: number) => `${idBase}-option-${position}`;

    function openPalette() {
        setOpen(true);
    }

    function closePalette(clearTerm: boolean) {
        setOpen(false);
        if (clearTerm) setTerm("");
        const target = trigger.current;
        if (target === null) return;
        suppressTriggerOpen.current = true;
        target.focus();
    }

    useEffect(() => {
        const onPress = (event: globalThis.KeyboardEvent) => {
            if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
            if (event.key.toLowerCase() !== "k") return;
            if (event.target !== trigger.current && isTyping(event.target)) return;
            event.preventDefault();
            setOpen(true);
        };
        window.addEventListener("keydown", onPress);
        return () => window.removeEventListener("keydown", onPress);
    }, []);

    useEffect(() => {
        if (!open) return;
        const input = paletteField.current;
        if (input === null) return;
        input.focus();
        input.select();
    }, [open]);

    useEffect(() => {
        if (!open) return;
        const previous = document.body.style.overflow;
        document.body.style.overflow = "hidden";
        return () => {
            document.body.style.overflow = previous;
        };
    }, [open]);

    useEffect(() => {
        if (notice === "") return;
        const id = window.setTimeout(() => setNotice(""), DURATION_NOTICE_MS);
        return () => window.clearTimeout(id);
    }, [notice]);

    useEffect(() => {
        if (!showList || indexActive < 0) return;
        const active = document.getElementById(idOption(indexActive));
        active?.scrollIntoView({ block: "nearest" });
    }, [showList, indexActive]);

    function goTo(path: string) {
        const moved = guard.tryNavigate(path);
        closePalette(moved);
    }

    function copyCommand(text: string) {
        if (typeof navigator === "undefined" || !navigator.clipboard?.writeText) {
            setNotice(translate("shell.copyFailure", { command: text }));
            return;
        }
        navigator.clipboard.writeText(text).then(
            () => setNotice(translate("shell.copySuccess", { command: text })),
            () => setNotice(translate("shell.copyFailure", { command: text })),
        );
    }

    function run(option: OptionSearch) {
        if (option.destination.kind === "caminho") {
            goTo(option.destination.path);
            return;
        }
        copyCommand(option.destination.text);
    }

    function onTriggerFocus() {
        if (suppressTriggerOpen.current) {
            suppressTriggerOpen.current = false;
            return;
        }
        openPalette();
    }

    function onPalettePress(event: KeyboardEvent<HTMLInputElement>) {
        if (event.key === "Escape") {
            event.preventDefault();
            event.stopPropagation();
            closePalette(true);
            return;
        }
        if (event.key === "Tab") {
            const root = panel.current;
            if (root === null) return;
            const focusable = focusableWithin(root);
            if (focusable.length === 0) {
                event.preventDefault();
                return;
            }
            const first = focusable[0];
            const last = focusable[focusable.length - 1];
            if (first === undefined || last === undefined) {
                event.preventDefault();
                return;
            }
            if (event.shiftKey && document.activeElement === first) {
                event.preventDefault();
                last.focus();
            } else if (!event.shiftKey && document.activeElement === last) {
                event.preventDefault();
                first.focus();
            }
            return;
        }
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            if (options.length === 0) return;
            event.preventDefault();
            setOpen(true);
            const step = event.key === "ArrowDown" ? 1 : -1;
            const total = options.length;
            setIndex(((indexActive + step) % total + total) % total);
            return;
        }
        if (event.key === "Enter") {
            const chosen = options[indexActive];
            if (!showList || !chosen) return;
            event.preventDefault();
            run(chosen);
        }
    }

    const placeholder = translate(
        variant === "panel"
            ? "navigation.panelSearchPlaceholder"
            : "shell.searchPlaceholder",
    );

    return (
        <div
            className={
                variant === "panel" ? "poph-gsearch poph-gsearch--panel" : "poph-gsearch"
            }
        >
            <label htmlFor={idTrigger} className="poph-gsearch__hidden">
                {translate("shell.searchLabel")}
            </label>
            <span className="poph-gsearch__icon" aria-hidden="true">
                <IconSearch size={13} />
            </span>
            <input
                id={idTrigger}
                ref={trigger}
                type="text"
                role="combobox"
                className="poph-gsearch__field"
                placeholder={placeholder}
                autoComplete="off"
                spellCheck={false}
                readOnly
                aria-haspopup="dialog"
                aria-expanded={open}
                aria-controls={open ? idPalette : undefined}
                aria-keyshortcuts="Control+K Meta+K"
                onFocus={onTriggerFocus}
                onClick={openPalette}
                onKeyDown={(event) => {
                    if (
                        event.key === "Enter" ||
                        event.key === " " ||
                        event.key === "ArrowDown"
                    ) {
                        event.preventDefault();
                        openPalette();
                    }
                }}
            />
            <kbd className="poph-gsearch__shortcut" aria-hidden="true">
                {textShortcut()}
            </kbd>
            {open &&
                createPortal(
                    <div
                        className="poph-cmdpal__backdrop"
                        data-testid="search-palette-backdrop"
                        onClick={(event) => {
                            if (event.target !== event.currentTarget) return;
                            closePalette(true);
                        }}
                    >
                        <div
                            id={idPalette}
                            ref={panel}
                            className="poph-cmdpal"
                            role="dialog"
                            aria-modal="true"
                            aria-label={translate("shell.searchLabel")}
                        >
                            <div className="poph-cmdpal__head">
                                <span className="poph-cmdpal__icon" aria-hidden="true">
                                    <IconSearch size={16} />
                                </span>
                                <label htmlFor={idPaletteField} className="poph-gsearch__hidden">
                                    {translate("shell.searchLabel")}
                                </label>
                                <input
                                    id={idPaletteField}
                                    ref={paletteField}
                                    type="text"
                                    role="combobox"
                                    className="poph-cmdpal__field"
                                    placeholder={placeholder}
                                    autoComplete="off"
                                    spellCheck={false}
                                    value={term}
                                    aria-expanded={showList}
                                    aria-controls={showList ? idList : undefined}
                                    aria-autocomplete="list"
                                    aria-activedescendant={
                                        showList && indexActive >= 0
                                            ? idOption(indexActive)
                                            : undefined
                                    }
                                    onChange={(event) => {
                                        setTerm(event.target.value);
                                        setIndex(0);
                                    }}
                                    onKeyDown={onPalettePress}
                                />
                            </div>
                            {showList && (
                                <div
                                    id={idList}
                                    className="poph-cmdpal__list"
                                    role={options.length > 0 ? "listbox" : undefined}
                                    aria-label={
                                        options.length > 0
                                            ? translate("shell.searchResultsLabel")
                                            : undefined
                                    }
                                >
                                    {options.length === 0 ? (
                                        <p className="poph-cmdpal__empty" role="status">
                                            {translate("shell.searchEmpty", {
                                                query: term.trim(),
                                            })}
                                        </p>
                                    ) : (
                                        GROUPS_SEARCH.map((group) => {
                                            const ofGroup = options
                                                .map((option, position) => ({
                                                    option,
                                                    position,
                                                }))
                                                .filter(
                                                    ({ option }) => option.group === group,
                                                );
                                            if (ofGroup.length === 0) return null;
                                            const idTitle = `${idBase}-group-${GROUPS_SEARCH.indexOf(group)}`;
                                            return (
                                                <div
                                                    key={group}
                                                    role="group"
                                                    aria-labelledby={idTitle}
                                                >
                                                    <div
                                                        id={idTitle}
                                                        className="poph-cmdpal__group"
                                                    >
                                                        {translate(
                                                            SEARCH_GROUP_KEYS[group],
                                                        )}
                                                    </div>
                                                    {ofGroup.map(
                                                        ({ option, position }) => {
                                                            const active =
                                                                position === indexActive;
                                                            return (
                                                                <div
                                                                    key={option.key}
                                                                    id={idOption(position)}
                                                                    role="option"
                                                                    aria-selected={active}
                                                                    className={
                                                                        active
                                                                            ? "poph-cmdpal__option poph-cmdpal__option--active"
                                                                            : "poph-cmdpal__option"
                                                                    }
                                                                    onMouseDown={(event) =>
                                                                        event.preventDefault()
                                                                    }
                                                                    onMouseEnter={() =>
                                                                        setIndex(position)
                                                                    }
                                                                    onClick={() =>
                                                                        run(option)
                                                                    }
                                                                >
                                                                    <span className="poph-cmdpal__option-label">
                                                                        {option.label}
                                                                    </span>
                                                                    {option.detail !==
                                                                        undefined && (
                                                                        <span className="poph-cmdpal__option-detail">
                                                                            {
                                                                                option.detail
                                                                            }
                                                                        </span>
                                                                    )}
                                                                </div>
                                                            );
                                                        },
                                                    )}
                                                </div>
                                            );
                                        })
                                    )}
                                </div>
                            )}
                            <div
                                role="status"
                                className={
                                    notice === ""
                                        ? "poph-gsearch__hidden"
                                        : "poph-cmdpal__notice"
                                }
                            >
                                {notice}
                            </div>
                            <div className="poph-cmdpal__foot">
                                <span className="poph-cmdpal__hint">
                                    <kbd>↑</kbd>
                                    <kbd>↓</kbd>
                                    {translate("shell.shortcutNavigate")}
                                </span>
                                <span className="poph-cmdpal__hint">
                                    <kbd>↵</kbd>
                                    {translate("shell.shortcutActivate")}
                                </span>
                                <span className="poph-cmdpal__hint">
                                    <kbd>esc</kbd>
                                    {translate("shell.shortcutClose")}
                                </span>
                            </div>
                        </div>
                    </div>,
                    document.body,
                )}
        </div>
    );
}
