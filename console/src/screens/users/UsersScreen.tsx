import { useI18n } from "../../i18n";
import { PageHeader } from "../../ui/PageHeader";
import { UsersTab } from "../../extensions/directory/company/UsersTab";
import "../../styles/company.css";

export function UsersScreen() {
    const { translate: t } = useI18n();

    return (
        <main className="poph-co">
            <PageHeader title={t("shell.navTeam")} />
            <UsersTab />
        </main>
    );
}
