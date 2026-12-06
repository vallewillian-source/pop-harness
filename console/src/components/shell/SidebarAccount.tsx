import { IconChevronDown } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { TranslationKey } from "../../i18n/catalog";
import { useSession } from "../../session/Session";
import type { SessionRole } from "../../session/access";
import { AccountMenu } from "./AccountMenu";

export type SidebarAccountProps = {
    orgId: string;
    orgName: string;
    onOpenShortcuts: () => void;
    collapsed?: boolean;
};

const ROLE_KEYS: Record<SessionRole, TranslationKey> = {
    owner: "shell.roleOwner",
    admin: "shell.roleAdmin",
    manager: "shell.roleManager",
    operator: "shell.roleOperator",
    viewer: "shell.roleViewer",
    service: "shell.roleService",
};

function initialsOf(name: string, locale: string): string {
    const parts = name.trim().split(/\s+/).filter(Boolean);
    if (parts.length === 0) return "";
    const first = parts[0]?.charAt(0) ?? "";
    const last = parts.length > 1 ? (parts[parts.length - 1]?.charAt(0) ?? "") : "";
    return `${first}${last}`.toLocaleUpperCase(locale);
}

export function SidebarAccount({
    orgId,
    orgName,
    onOpenShortcuts,
    collapsed = false,
}: SidebarAccountProps) {
    const { translate, locale } = useI18n();
    const { session } = useSession();
    const name = session?.user?.display_name?.trim() || translate("shell.accountName");
    const initial = initialsOf(name, locale);
    const role =
        session === null || session === undefined
            ? ""
            : session.kind === "token"
              ? translate(
                    session.scope === "global"
                        ? "shell.tokenScopeGlobal"
                        : "shell.tokenScopeOrg",
                )
              : session.role === null
                ? ""
                : translate(ROLE_KEYS[session.role]);
    const label = `${name} · ${translate("shell.accountMenuLabel")}`;
    const roleLine =
        role === "" ? "" : `${role} · ${translate("shell.accountAvailable")}`;

    return (
        <AccountMenu
            orgId={orgId}
            orgName={orgName}
            onOpenShortcuts={onOpenShortcuts}
            trigger={
                <button
                    type="button"
                    className={
                        collapsed
                            ? "poph-rail-account poph-rail-account--collapsed"
                            : "poph-rail-account"
                    }
                    aria-label={label}
                >
                    <span
                        className="poph-rail-account__avatar"
                        data-initial={initial}
                        aria-hidden="true"
                    />
                    <span className="poph-rail-account__presence" aria-hidden="true" />
                    <span className="poph-rail-account__text">
                        <span className="poph-rail-account__name">{name}</span>
                        {roleLine !== "" && (
                            <span className="poph-rail-account__role">{roleLine}</span>
                        )}
                    </span>
                    <span className="poph-rail-account__chevron" aria-hidden="true">
                        <IconChevronDown size={14} />
                    </span>
                </button>
            }
        />
    );
}
