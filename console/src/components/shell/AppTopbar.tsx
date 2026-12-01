import { IconBuilding, SofaStatusIndicator } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import { useSession } from "../../session/Session";
import { useHealth } from "../health";
import { AccountMenu } from "./AccountMenu";
import { GlobalSearch } from "./GlobalSearch";
import { ModeChip } from "./ModeChip";
import "../../styles/app-topbar.css";

export type AppTopbarProps = {
    orgs: { id: string; name: string }[];
    orgId: string;
    orgName: string;
    onOpenShortcuts: () => void;
};

export function AppTopbar({ orgs, orgId, orgName, onOpenShortcuts }: AppTopbarProps) {
    const { translate } = useI18n();
    const { session } = useSession();
    const { health, disconnected, degraded } = useHealth();
    const healthy = health?.status === "ok" && !disconnected && !degraded;
    const label = healthy
        ? translate("shell.statusOk")
        : disconnected
          ? translate("shell.statusOffline")
          : translate("shell.statusNotConfigured");
    const tone = healthy ? "success" : disconnected ? "danger" : "attention";

    return (
        <header className="poph-topbar-shell poph-topbar-app">
            <div className="poph-topbar-app__brand">
                <span className="poph-topbar-app__mark">{translate("shell.brandName")}</span>
                <span className="poph-topbar-app__divider" aria-hidden="true" />
                <span className="poph-topbar-app__org">
                    <IconBuilding size={14} />
                    <span className="poph-topbar-app__org-name">{orgName}</span>
                </span>
            </div>
            <div className="poph-topbar-app__search">
                <GlobalSearch orgs={session?.orgs ?? orgs} orgId={orgId} />
            </div>
            <div className="poph-topbar-app__actions">
                <SofaStatusIndicator
                    tone={tone}
                    className={
                        healthy
                            ? "poph-topbar-app__status poph-topbar-app__status--ok"
                            : "poph-topbar-app__status"
                    }
                >
                    {label}
                </SofaStatusIndicator>
                <ModeChip />
                <AccountMenu orgId={orgId} orgName={orgName} onOpenShortcuts={onOpenShortcuts} />
            </div>
        </header>
    );
}
