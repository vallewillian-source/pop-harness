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

export function SidebarAccount({
    orgId,
    orgName,
    onOpenShortcuts,
    collapsed = false,
}: SidebarAccountProps) {
    const { translate, locale } = useI18n();
    const { session } = useSession();
    const name = session?.user?.display_name?.trim() || translate("shell.accountName");
    const initial = name.trim().charAt(0).toLocaleUpperCase(locale);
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
                    title={collapsed ? label : undefined}
                >
                    <span
                        className="poph-rail-account__avatar"
                        data-initial={initial}
                        aria-hidden="true"
                    />
                    <span className="poph-rail-account__presence" aria-hidden="true" />
                    <span className="poph-rail-account__text">
                        <span className="poph-rail-account__name">{name}</span>
                        {role !== "" && (
                            <span className="poph-rail-account__role">{role}</span>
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
