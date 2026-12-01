import { NavLink } from "react-router-dom";
import { SHELL_NAV } from "./nav";
import type { HomeCounts } from "./homeData";
import { useI18n } from "../../i18n";

export type AppSidebarRailProps = {
    orgId: string;
    counts: HomeCounts;
    onOpenShortcuts: () => void;
};

export function AppSidebarRail({ orgId, counts, onOpenShortcuts }: AppSidebarRailProps) {
    const { translate } = useI18n();
    return (
        <aside className="poph-rail-shell">
            <nav>
                {SHELL_NAV.map((item) => (
                    <NavLink key={item.id} to={item.route(orgId)}>
                        {translate(item.labelKey)}
                        {item.counter ? ` ${counts[item.counter]}` : ""}
                    </NavLink>
                ))}
            </nav>
            <button type="button" onClick={onOpenShortcuts}>
                ?
            </button>
        </aside>
    );
}
