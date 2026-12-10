import { useEffect, useId, useRef, useState, type KeyboardEvent } from "react";
import { useLocation } from "react-router-dom";
import { IconSearch } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { useUiConfig } from "../../ui/UiConfigProvider";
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
    SHELL_NAV,
    SHELL_NAV_ADVANCED,
    type ShellNavId,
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

function screensFor(
    orgId: string,
    agentId: string | null,
    advanced: boolean,
    admin: boolean,
    popAuth: boolean,
    translate: ReturnType<typeof useI18n>["translate"],
): ScreenSearchable[] {
    const items = allowedShellNav(
        advanced ? [...SHELL_NAV, ...SHELL_NAV_ADVANCED] : [...SHELL_NAV],
        admin,
        popAuth,
    );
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
    const { translate } = useI18n();
    const { pathname } = useLocation();
    const guard = useGuardChanges();
    const { advanced } = useConsoleMode();
    const { session, canAdmin } = useSession();
    const ui = useUiConfig();
    const field = useRef<HTMLInputElement>(null);
    const idBase = useId();
    const [term, setTerm] = useState("");
    const [opened, setOpened] = useState(false);
    const [index, setIndex] = useState(0);
    const [notice, setNotice] = useState("");
    const screens = screensFor(
        orgId,
        agentFromPath(pathname),
        advanced,
        canAdmin,
        ui.pop_auth && session?.kind === "human",
        translate,
    );
    const options: OptionSearch[] = searchEverything(
        term,
        orgs.map((org) => ({ id: org.id, name: org.name, slug: org.slug ?? "" })),
        screens,
        advanced ? pophCommands() : [],
    );
    const showList = opened && term.trim() !== "";
    const indexActive = options.length === 0 ? -1 : Math.min(index, options.length - 1);
    const idField = `${idBase}-field`;
    const idList = `${idBase}-list`;
    const idOption = (position: number) => `${idBase}-option-${position}`;

    useEffect(() => {
        const onPress = (event: globalThis.KeyboardEvent) => {
            if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey) return;
            if (event.key.toLowerCase() !== "k") return;
            const input = field.current;
            if (!input) return;
            if (event.target !== input && isTyping(event.target)) return;
            event.preventDefault();
            input.focus();
            input.select();
        };
        window.addEventListener("keydown", onPress);
        return () => window.removeEventListener("keydown", onPress);
    }, []);

    useEffect(() => {
        if (notice === "") return;
        const id = window.setTimeout(() => setNotice(""), DURATION_NOTICE_MS);
        return () => window.clearTimeout(id);
    }, [notice]);

    function goTo(path: string) {
        const moved = guard.tryNavigate(path);
        setOpened(false);
        if (moved) setTerm("");
    }

    function copyCommand(text: string) {
        setOpened(false);
        setTerm("");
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

    function onPress(event: KeyboardEvent<HTMLInputElement>) {
        if (event.key === "ArrowDown" || event.key === "ArrowUp") {
            if (options.length === 0) return;
            event.preventDefault();
            setOpened(true);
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
            return;
        }
        if (event.key === "Escape") {
            if (term === "") return;
            event.preventDefault();
            setTerm("");
            setOpened(false);
        }
    }

    return (
        <div
            className={
                variant === "panel" ? "poph-gsearch poph-gsearch--panel" : "poph-gsearch"
            }
        >
            <label htmlFor={idField} className="poph-gsearch__hidden">
                {translate("shell.searchLabel")}
            </label>
            <span className="poph-gsearch__icon" aria-hidden="true">
                <IconSearch size={13} />
            </span>
            <input
                id={idField}
                ref={field}
                type="text"
                role="combobox"
                className="poph-gsearch__field"
                placeholder={translate(
                    variant === "panel"
                        ? "navigation.panelSearchPlaceholder"
                        : "shell.searchPlaceholder",
                )}
                autoComplete="off"
                spellCheck={false}
                value={term}
                aria-expanded={showList}
                aria-controls={showList ? idList : undefined}
                aria-autocomplete="list"
                aria-keyshortcuts="Control+K Meta+K"
                aria-activedescendant={
                    showList && indexActive >= 0 ? idOption(indexActive) : undefined
                }
                onChange={(event) => {
                    setTerm(event.target.value);
                    setIndex(0);
                    setOpened(true);
                }}
                onFocus={() => setOpened(true)}
                onBlur={() => setOpened(false)}
                onKeyDown={onPress}
            />
            <kbd className="poph-gsearch__shortcut" aria-hidden="true">
                {textShortcut()}
            </kbd>
            {showList && (
                <div
                    id={idList}
                    className="poph-gsearch__list"
                    role={options.length > 0 ? "listbox" : undefined}
                    aria-label={options.length > 0 ? translate("shell.searchResultsLabel") : undefined}
                >
                    {options.length === 0 ? (
                        <p className="poph-gsearch__empty" role="status">
                            {translate("shell.searchEmpty", { query: term.trim() })}
                        </p>
                    ) : (
                        GROUPS_SEARCH.map((group) => {
                            const ofGroup = options
                                .map((option, position) => ({ option, position }))
                                .filter(({ option }) => option.group === group);
                            if (ofGroup.length === 0) return null;
                            const idTitle = `${idBase}-group-${GROUPS_SEARCH.indexOf(group)}`;
                            return (
                                <div key={group} role="group" aria-labelledby={idTitle}>
                                    <div id={idTitle} className="poph-gsearch__group">
                                        {translate(SEARCH_GROUP_KEYS[group])}
                                    </div>
                                    {ofGroup.map(({ option, position }) => {
                                        const active = position === indexActive;
                                        return (
                                            <div
                                                key={option.key}
                                                id={idOption(position)}
                                                role="option"
                                                aria-selected={active}
                                                className={
                                                    active
                                                        ? "poph-gsearch__option poph-gsearch__option--active"
                                                        : "poph-gsearch__option"
                                                }
                                                onMouseDown={(event) => event.preventDefault()}
                                                onClick={() => run(option)}
                                            >
                                                <span className="poph-gsearch__option-label">
                                                    {option.label}
                                                </span>
                                                {option.detail !== undefined && (
                                                    <span className="poph-gsearch__option-detail">
                                                        {option.detail}
                                                    </span>
                                                )}
                                            </div>
                                        );
                                    })}
                                </div>
                            );
                        })
                    )}
                </div>
            )}
            <div
                role="status"
                className={notice === "" ? "poph-gsearch__hidden" : "poph-gsearch__notice"}
            >
                {notice}
            </div>
        </div>
    );
}
