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
import { useSession } from "../../session/Session";
import { IconCircleHelp } from "./icons";
import { useConsoleMode } from "./mode";

export type AccountMenuProps = {
    orgId: string;
    orgName: string;
    onOpenShortcuts: () => void;
    global?: boolean;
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
}: AccountMenuProps) {
    const { translate, locale, setLocale } = useI18n();
    const { session, signOut, canAdmin } = useSession();
    const { advanced, toggleMode } = useConsoleMode();
    const navigate = useNavigate();
    const nextLocale = locale === "pt-BR" ? "en-US" : "pt-BR";
    const nextLanguage = translate(
        nextLocale === "pt-BR" ? "common.languagePortuguese" : "common.languageEnglish",
    );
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
        {
            id: "help",
            label: translate("shell.accountHelp"),
            icon: <IconCircleHelp size={14} />,
            onSelect: onOpenShortcuts,
        },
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

    return (
        <SofaMenu
            label={translate("shell.accountMenuLabel")}
            align="end"
            className="poph-account-menu"
            items={items}
            trigger={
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
            }
        />
    );
}
