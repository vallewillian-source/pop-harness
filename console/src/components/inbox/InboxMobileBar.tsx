import { SofaAvatar, SofaMenu, type SofaMenuItemSpec } from "@sofacoding/sofa-ui";
import { useNavigate } from "react-router-dom";
import { useI18n } from "../../i18n";
import { IconMenu } from "../shell/icons";

export type InboxMobileBarProps = {
    orgId: string;
    orgName: string;
    accountName: string;
};

export function InboxMobileBar({ orgId, orgName, accountName }: InboxMobileBarProps) {
    const { translate: t } = useI18n();
    const navigate = useNavigate();
    const base = `/orgs/${encodeURIComponent(orgId)}`;

    const items: SofaMenuItemSpec[] = [
        {
            id: "home",
            label: t("shell.navHome"),
            onSelect: () => navigate(`${base}/inicio`),
        },
        {
            id: "inbox",
            label: t("shell.navInbox"),
            onSelect: () => navigate(`${base}/inbox`),
        },
        {
            id: "internal",
            label: t("inbox.scopeInternal"),
            onSelect: () => navigate(`${base}/inbox/internal`),
        },
        {
            id: "help",
            label: t("shell.accountHelp"),
            onSelect: () => navigate(`${base}/ajuda`),
        },
    ];

    return (
        <header className="poph-inbox-mobilebar">
            <SofaMenu
                className="poph-inbox-menu"
                label={t("inbox.openNavigation")}
                items={items}
                trigger={
                    <button
                        type="button"
                        className="poph-inbox-mobilebar__menu"
                        aria-label={t("inbox.openNavigation")}
                    >
                        <IconMenu size={18} aria-hidden="true" />
                    </button>
                }
            />
            <span className="poph-inbox-mobilebar__org">{orgName}</span>
            <SofaAvatar
                className="poph-inbox-mobilebar__avatar"
                name={accountName.trim() === "" ? "?" : accountName}
                size={32}
                identity="members"
            />
        </header>
    );
}
