import { useHealth } from "../health";
import { useI18n } from "../../i18n";

export type AppFooterProps = {
    updatedAt?: Date | null;
};

export function AppFooter({ updatedAt }: AppFooterProps) {
    const { translate } = useI18n();
    const { health } = useHealth();
    const version = health?.version ?? "0.1.0";
    return (
        <footer className="poph-footer-shell">
            <span>{translate("shell.footerVersion", { version })}</span>
            <span>
                {updatedAt
                    ? translate("shell.footerUpdatedAt", {
                          time: updatedAt.toLocaleTimeString(undefined, {
                              hour: "2-digit",
                              minute: "2-digit",
                          }),
                      })
                    : translate("shell.footerUpdatedNow")}
            </span>
        </footer>
    );
}
