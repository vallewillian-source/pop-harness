import { useEffect, useState } from "react";
import { useI18n } from "../../i18n";
import { useHealth } from "../health";
import "../../styles/app-rail.css";

export type AppFooterProps = {
    updatedAt?: Date | null;
};

const CLOCK_INTERVAL_MS = 30_000;
const MINUTE_SECONDS = 60;
const HOUR_SECONDS = 3_600;

export function AppFooter({ updatedAt }: AppFooterProps) {
    const { health } = useHealth();
    const { translate, formatTime } = useI18n();
    const [now, setNow] = useState(() => Date.now());

    useEffect(() => {
        const id = window.setInterval(() => setNow(Date.now()), CLOCK_INTERVAL_MS);
        return () => window.clearInterval(id);
    }, []);

    const version = health?.version ?? "—";
    const reference = updatedAt ?? null;
    const elapsed =
        reference === null ? 0 : Math.max(0, Math.floor((now - reference.getTime()) / 1000));
    const updated =
        reference === null || elapsed < MINUTE_SECONDS
            ? translate("shell.footerUpdatedNow")
            : elapsed < HOUR_SECONDS
              ? translate("shell.footerUpdatedMinutes", {
                    minutes: Math.floor(elapsed / MINUTE_SECONDS),
                })
              : translate("shell.footerUpdatedAt", { time: formatTime(reference) });

    return (
        <footer className="poph-footer">
            <div className="poph-footer__rule" />
            <div className="poph-footer__row">
                <span className="poph-footer__version">
                    {translate("shell.footerVersion", { version })}
                </span>
                <span className="poph-footer__updated">{updated}</span>
            </div>
        </footer>
    );
}
