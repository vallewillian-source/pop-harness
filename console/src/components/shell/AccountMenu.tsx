import { useState, type ReactElement, type ReactNode } from "react";
import {
    IconBuilding,
    IconChevronDown,
    IconGrid,
    IconKey,
    IconLogOut,
    IconSliders,
    SofaIcon,
    SofaMenu,
    type SofaIconProps,
    type SofaMenuItemSpec,
} from "@sofacoding/sofa-ui";
import { useNavigate } from "react-router-dom";
import { useI18n } from "../../i18n";
import { detectCapability } from "../../notifications/capability";
import { currentNotificationPermission } from "../../notifications/permission";
import { readNotificationPreference } from "../../notifications/preferences";
import { useSession } from "../../session/Session";
import { useTheme } from "../../ui/theme";
import { NotificationBellIcon } from "../notifications/NotificationPrompt";
import { notificationShortStateKey } from "../notifications/NotificationGuidance";
import { NotificationSettingsDialog } from "../notifications/NotificationSettingsDialog";
import { IconCircleHelp, IconMoon, IconSun } from "./icons";
import { useConsoleMode } from "./mode";
import { shellRoute } from "./nav";

export type AccountMenuProps = {
    orgId: string;
    orgName: string;
    onOpenShortcuts: () => void;
    global?: boolean;
    trigger?: ReactNode;
};

function IconGlobe(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <circle cx="12" cy="12" r="9" />
            <path d="M12 3a14.5 14.5 0 0 0 0 18 14.5 14.5 0 0 0 0-18" />
            <path d="M3 12h18" />
        </SofaIcon>
    );
}

export function AccountMenu({
    orgId,
    orgName,
    onOpenShortcuts,
    global = false,
    trigger,
}: AccountMenuProps) {
    const { translate, locale, setLocale } = useI18n();
    const { session, signOut, canAdmin } = useSession();
    const { advanced, toggleMode } = useConsoleMode();
    const { theme, toggleTheme } = useTheme();
    const navigate = useNavigate();
    const scoped = !global && orgId !== "";
    const [settingsOpen, setSettingsOpen] = useState(false);
    const [, setSnapshot] = useState(0);
    const notificationStateKey = scoped
        ? notificationShortStateKey(
              detectCapability().state,
              currentNotificationPermission(),
              readNotificationPreference(orgId),
          )
        : "shell.notificationsOff";

    const onOpenChange = (open: boolean) => {
        if (!open) return;
        setSnapshot((value) => value + 1);
    };

    const nextLocale = locale === "pt-BR" ? "en-US" : "pt-BR";
    const nextLanguage = translate(
        nextLocale === "pt-BR" ? "common.languagePortuguese" : "common.languageEnglish",
    );
    const nextTheme = theme === "dark" ? "light" : "dark";
    const nextThemeName = translate(nextTheme === "dark" ? "shell.themeDark" : "shell.themeLight");
    const accountName = translate("shell.accountName");
    const accountInitial = accountName.trim().charAt(0).toLocaleUpperCase(locale);

    const items: SofaMenuItemSpec[] = [
        {
            id: "company",
            label: global
                ? translate("shell.globalCompanies")
                : translate("shell.accountOrg", { name: orgName }),
            icon: <IconBuilding size={14} />,
            disabled: true,
            onSelect: () => undefined,
        },
        ...(global
            ? [
                  {
                      id: "back",
                      label: translate("shell.accountBackToConsole"),
                      icon: <IconGrid size={14} />,
                      onSelect: () =>
                          orgId !== ""
                              ? navigate(`/orgs/${encodeURIComponent(orgId)}/inicio`)
                              : navigate("/orgs"),
                  },
              ]
            : session?.scope === "global" && canAdmin
              ? [
                    {
                        id: "companies",
                        label: translate("shell.accountCompanies"),
                        icon: <IconGrid size={14} />,
                        onSelect: () => navigate("/orgs"),
                    },
                ]
              : []),
        {
            id: "language",
            label: translate("shell.accountLanguageSwitch", { language: nextLanguage }),
            icon: <IconGlobe size={14} />,
            onSelect: () => setLocale(nextLocale),
        },
        {
            id: "mode",
            label: advanced ? translate("shell.accountModeOn") : translate("shell.accountModeOff"),
            icon: <IconSliders size={14} />,
            onSelect: toggleMode,
        },
        {
            id: "theme",
            label: translate("shell.accountThemeSwitch", { theme: nextThemeName }),
            icon: nextTheme === "light" ? <IconSun size={14} /> : <IconMoon size={14} />,
            onSelect: toggleTheme,
        },
        ...(scoped
            ? [
                  {
                      id: "notifications",
                      label: translate("shell.accountNotifications", {
                          state: translate(notificationStateKey),
                      }),
                      icon: <NotificationBellIcon size={14} />,
                      onSelect: () => setSettingsOpen(true),
                  },
              ]
            : []),
        ...(!global && canAdmin
            ? [
                  {
                      id: "access",
                      label: translate("shell.accountAccess"),
                      icon: <IconKey size={14} />,
                      onSelect: () =>
                          navigate(`/orgs/${encodeURIComponent(orgId)}/empresa/acesso`),
                  },
              ]
            : []),
        ...(orgId !== ""
            ? [
                  {
                      id: "help",
                      label: translate("shell.navHelp"),
                      icon: <IconCircleHelp size={14} />,
                      onSelect: () => navigate(shellRoute("help", orgId)),
                  },
              ]
            : [
                  {
                      id: "help",
                      label: translate("shell.accountHelp"),
                      icon: <IconCircleHelp size={14} />,
                      onSelect: onOpenShortcuts,
                  },
              ]),
        {
            id: "sign-out",
            label: translate("shell.accountSignOut"),
            icon: <IconLogOut size={14} />,
            danger: true,
            onSelect: () => {
                signOut();
                navigate("/login", { replace: true });
            },
        },
    ];

    const defaultTrigger = (
        <button
            type="button"
            className="poph-account"
            aria-label={`${accountName} · ${translate("shell.accountMenuLabel")}`}
        >
            <span
                className="poph-account__avatar"
                data-initial={accountInitial}
                aria-hidden="true"
            />
            <span className="poph-account__name">{accountName}</span>
            <span className="poph-account__chevron" aria-hidden="true">
                <IconChevronDown size={10} />
            </span>
        </button>
    );

    return (
        <>
            <SofaMenu
                label={translate("shell.accountMenuLabel")}
                align="end"
                className="poph-account-menu"
                items={items}
                onOpenChange={onOpenChange}
                trigger={(trigger ?? defaultTrigger) as ReactElement}
            />
            {scoped && (
                <NotificationSettingsDialog
                    orgId={orgId}
                    open={settingsOpen}
                    onOpenChange={(open) => {
                        setSettingsOpen(open);
                        setSnapshot((value) => value + 1);
                    }}
                />
            )}
        </>
    );
}
