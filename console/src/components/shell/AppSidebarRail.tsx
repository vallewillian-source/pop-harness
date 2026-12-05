import { Fragment, type ComponentType } from "react";
import { Link, useLocation } from "react-router-dom";
import {
    SofaCountChip,
    SofaIconButton,
    SofaSidebarRail,
    type SofaIconProps,
} from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { useSession } from "../../session/Session";
import { useHealth } from "../health";
import { useUiConfig } from "../../ui/UiConfigProvider";
import { IconBotOutline } from "./icons";
import { useConsoleMode } from "./mode";
import type { HomeCounts } from "./homeData";
import {
    allowedShellNav,
    isShellNavActive,
    SHELL_NAV,
    SHELL_NAV_ADVANCED,
    type ShellNavItem,
} from "./nav";
import "../../styles/app-rail.css";

const RAIL_ICONS: Partial<Record<TranslationKey, ComponentType<SofaIconProps>>> = {
    "shell.navAssistants": IconBotOutline,
};

export type AppSidebarRailProps = {
    orgId: string;
    counts: HomeCounts;
    unreadCount?: number;
    onOpenShortcuts: () => void;
    assistantOpen?: boolean;
    onToggleAssistant?: () => void;
};

function RailItem({
    item,
    orgId,
    pathname,
    counts,
    unreadCount,
    assistantOpen,
    onToggleAssistant,
}: {
    item: ShellNavItem;
    orgId: string;
    pathname: string;
    counts: HomeCounts;
    unreadCount: number;
    assistantOpen: boolean;
    onToggleAssistant?: () => void;
}) {
    const { translate } = useI18n();
    const label = translate(item.labelKey);
    const active = isShellNavActive(item, pathname, orgId);
    const count =
        item.counter === undefined
            ? 0
            : item.counter === "inbox"
              ? unreadCount
              : counts[item.counter];
    const attention = item.counter === "inbox" && count > 0;
    const Icon = RAIL_ICONS[item.labelKey] ?? item.icon;

    if (item.toggle === "assistant") {
        return (
            <button
                type="button"
                className={`poph-navrail__item poph-navrail__item--button${
                    assistantOpen ? " poph-navrail__item--assistant-open" : ""
                }`}
                aria-pressed={assistantOpen}
                onClick={onToggleAssistant}
            >
                <span className="poph-navrail__label">
                    <Icon size={16} className="poph-navrail__icon" />
                    <span className="poph-navrail__text">{label}</span>
                </span>
            </button>
        );
    }

    return (
        <Link
            to={item.route(orgId)}
            className={active ? "poph-navrail__item poph-navrail__item--active" : "poph-navrail__item"}
            aria-current={active ? "page" : undefined}
        >
            <span className="poph-navrail__label">
                <Icon size={16} className="poph-navrail__icon" />
                <span className="poph-navrail__text">{label}</span>
            </span>
            {count > 0 && (
                <SofaCountChip
                    className={
                        attention
                            ? "poph-navrail__count poph-navrail__count--attention"
                            : "poph-navrail__count"
                    }
                >
                    {count}
                </SofaCountChip>
            )}
        </Link>
    );
}

export function AppSidebarRail({
    orgId,
    counts,
    unreadCount = 0,
    onOpenShortcuts,
    assistantOpen = false,
    onToggleAssistant,
}: AppSidebarRailProps) {
    const { translate } = useI18n();
    const { health } = useHealth();
    const { advanced } = useConsoleMode();
    const { canAdmin } = useSession();
    const { pathname } = useLocation();
    const ui = useUiConfig();
    const version = health?.version ?? "—";
    const items = allowedShellNav(advanced ? [...SHELL_NAV, ...SHELL_NAV_ADVANCED] : SHELL_NAV, canAdmin);

    return (
        <SofaSidebarRail
            className="poph-navrail"
            label={translate("navigation.railLabel")}
            footer={
                <div className="poph-navrail__footer">
                    <span className="poph-navrail__version">
                        {translate("shell.railVersion", { version })}
                    </span>
                    <SofaIconButton
                        size={24}
                        className="poph-navrail__help"
                        label={translate("shell.helpTitle")}
                        onClick={onOpenShortcuts}
                    >
                        {translate("shell.helpButton")}
                    </SofaIconButton>
                </div>
            }
        >
            {items.map((item, index) => {
                const previous = items[index - 1];
                const divider = previous !== undefined && previous.section !== item.section;
                const heading = divider && item.section === 4;

                return (
                    <Fragment key={item.id}>
                        {divider && <div className="poph-navrail__divider" aria-hidden="true" />}
                        {heading && <span className="poph-navrail__section">{translate("shell.advancedGroup")}</span>}
                        <RailItem
                            item={item}
                            orgId={orgId}
                            pathname={pathname}
                            counts={counts}
                            unreadCount={unreadCount}
                            assistantOpen={assistantOpen}
                            onToggleAssistant={onToggleAssistant}
                        />
                    </Fragment>
                );
            })}
            {ui.links.length > 0 && (
                <>
                    <div className="poph-navrail__divider" aria-hidden="true" />
                    {ui.links.map((link, index) => (
                        <a
                            key={`${link.label}-${index}`}
                            className="poph-navrail__item poph-navrail__link"
                            href={link.url}
                            target="_blank"
                            rel="noopener noreferrer"
                        >
                            <span className="poph-navrail__label">
                                <span className="poph-navrail__text">{link.label}</span>
                            </span>
                        </a>
                    ))}
                </>
            )}
        </SofaSidebarRail>
    );
}
