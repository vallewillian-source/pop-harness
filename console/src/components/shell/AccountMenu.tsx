import { useCallback, useEffect, useState, type ReactElement, type ReactNode } from "react";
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
import {
    clearPushSubscriptionId,
    disablePush,
    enablePush,
    storedPushSubscriptionId,
    storePushSubscriptionId,
} from "../../api/push";
import { readInboxSoundEnabled, writeInboxSoundEnabled } from "../../hooks/useInboxAlerts";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { useTheme } from "../../ui/theme";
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

type NotificationState = "unsupported" | "blocked" | "off" | "enabled";

function IconGlobe(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <circle cx="12" cy="12" r="9" />
            <path d="M12 3a14.5 14.5 0 0 0 0 18 14.5 14.5 0 0 0 0-18" />
            <path d="M3 12h18" />
        </SofaIcon>
    );
}

function IconBell(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="M6 8a6 6 0 0 1 12 0c0 7 3 9 3 9H3s3-2 3-9" />
            <path d="M10.3 21a1.94 1.94 0 0 0 3.4 0" />
        </SofaIcon>
    );
}

function IconVolume(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="M11 5 6 9H2v6h4l5 4z" />
            <path d="M15.54 8.46a5 5 0 0 1 0 7.07" />
            <path d="M19.07 4.93a10 10 0 0 1 0 14.14" />
        </SofaIcon>
    );
}

function IconVolumeOff(props: SofaIconProps) {
    return (
        <SofaIcon {...props}>
            <path d="M11 5 6 9H2v6h4l5 4z" />
            <path d="m22 9-6 6" />
            <path d="m16 9 6 6" />
        </SofaIcon>
    );
}

function notificationsSupported(): boolean {
    return (
        typeof globalThis.Notification !== "undefined" &&
        typeof globalThis.navigator?.serviceWorker !== "undefined"
    );
}

async function currentBrowserSubscription(): Promise<PushSubscription | null> {
    try {
        const serviceWorker = globalThis.navigator?.serviceWorker;
        if (serviceWorker === undefined || typeof serviceWorker.getRegistration !== "function") {
            return null;
        }
        const registration = await serviceWorker.getRegistration();
        if (registration === undefined) return null;
        return (await registration.pushManager?.getSubscription?.()) ?? null;
    } catch {
        return null;
    }
}

function deriveNotificationState(
    orgId: string,
    browserSubscription: boolean,
): NotificationState {
    if (!notificationsSupported()) return "unsupported";
    const permission = globalThis.Notification.permission;
    if (permission === "denied") return "blocked";
    if (
        permission === "granted" &&
        (storedPushSubscriptionId(orgId) !== null || browserSubscription)
    ) {
        return "enabled";
    }
    return "off";
}

async function disableNotifications(orgId: string): Promise<void> {
    const stored = storedPushSubscriptionId(orgId);
    if (stored !== null) {
        await disablePush(orgId, stored);
        clearPushSubscriptionId(orgId);
        return;
    }
    const subscription = await currentBrowserSubscription();
    if (subscription === null) return;
    const record = await enablePush(orgId).catch(() => null);
    if (record !== null) {
        await disablePush(orgId, record.id);
        clearPushSubscriptionId(orgId);
        return;
    }
    await subscription.unsubscribe().catch(() => undefined);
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
    const [soundEnabled, setSoundEnabled] = useState<boolean>(readInboxSoundEnabled);
    const [notificationState, setNotificationState] = useState<NotificationState>(() =>
        scoped ? deriveNotificationState(orgId, false) : "off",
    );
    const [notificationBusy, setNotificationBusy] = useState(false);

    const refreshNotifications = useCallback(() => {
        if (!scoped) return;
        void currentBrowserSubscription().then((subscription) => {
            setNotificationState(deriveNotificationState(orgId, subscription !== null));
        });
    }, [orgId, scoped]);

    useEffect(() => {
        refreshNotifications();
    }, [refreshNotifications]);

    const onOpenChange = (open: boolean) => {
        if (!open) return;
        setSoundEnabled(readInboxSoundEnabled());
        refreshNotifications();
    };

    const toggleSound = () => {
        setSoundEnabled((current) => {
            const next = !current;
            writeInboxSoundEnabled(next);
            return next;
        });
    };

    const handleNotifications = async () => {
        if (
            notificationBusy ||
            notificationState === "unsupported" ||
            notificationState === "blocked"
        ) {
            return;
        }
        setNotificationBusy(true);
        if (notificationState === "enabled") {
            await disableNotifications(orgId).catch(() => undefined);
        } else {
            const record = await enablePush(orgId).catch(() => null);
            if (record !== null) storePushSubscriptionId(orgId, record.id);
        }
        const subscription = await currentBrowserSubscription();
        setNotificationState(deriveNotificationState(orgId, subscription !== null));
        setNotificationBusy(false);
    };

    const notificationStateKey =
        notificationState === "enabled"
            ? "shell.notificationsEnabled"
            : notificationState === "blocked"
              ? "shell.notificationsBlocked"
              : notificationState === "unsupported"
                ? "shell.notificationsUnsupported"
                : "shell.notificationsOff";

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
                      icon: <IconBell size={14} />,
                      disabled:
                          notificationBusy ||
                          notificationState === "unsupported" ||
                          notificationState === "blocked",
                      onSelect: () => {
                          void handleNotifications();
                      },
                  },
                  {
                      id: "sound",
                      label: translate("shell.accountSound", {
                          state: translate(soundEnabled ? "shell.soundOn" : "shell.soundOff"),
                      }),
                      icon: soundEnabled ? <IconVolume size={14} /> : <IconVolumeOff size={14} />,
                      onSelect: toggleSound,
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
        <SofaMenu
            label={translate("shell.accountMenuLabel")}
            align="end"
            className="poph-account-menu"
            items={items}
            onOpenChange={onOpenChange}
            trigger={(trigger ?? defaultTrigger) as ReactElement}
        />
    );
}
