import { useEffect, useState, type FormEvent } from "react";
import { IconLock, SofaButton } from "@sofacoding/sofa-ui";
import { useI18n } from "../../i18n";
import type { AssistantTrayItem } from "../../api/assistant";

export type AssistantTrayProps = {
    items: AssistantTrayItem[];
    open: boolean;
    selected: Set<string>;
    busy: boolean;
    reauthOpen: boolean;
    reauthError: string | null;
    reauthBusy: boolean;
    defaultEmail: string;
    onOpenChange: (open: boolean) => void;
    onToggle: (id: string) => void;
    onToggleAll: (checked: boolean) => void;
    onApprove: (ids: string[]) => void;
    onReauth: (email: string, password: string) => void;
    onReauthCancel: () => void;
};

function isSelectable(item: AssistantTrayItem): boolean {
    return item.state === "pending";
}

export function AssistantTray({
    items,
    open,
    selected,
    busy,
    reauthOpen,
    reauthError,
    reauthBusy,
    defaultEmail,
    onOpenChange,
    onToggle,
    onToggleAll,
    onApprove,
    onReauth,
    onReauthCancel,
}: AssistantTrayProps) {
    const { translate: t } = useI18n();
    const [email, setEmail] = useState(defaultEmail);
    const [password, setPassword] = useState("");

    useEffect(() => {
        if (!reauthOpen) {
            setPassword("");
            return;
        }
        setEmail(defaultEmail);
    }, [reauthOpen, defaultEmail]);

    if (items.length === 0) return null;

    const pending = items.filter((item) => item.state === "pending");
    const pendingIds = pending.map((item) => item.id);
    const count = pending.length;
    const readyLabel =
        count === 0
            ? t("assistant.trayAllSettled")
            : count === 1
              ? t("assistant.trayReadyOne")
              : t("assistant.trayReadyMany", { count: count });
    const allSelected = pendingIds.length > 0 && pendingIds.every((id) => selected.has(id));
    const someSelected = pendingIds.some((id) => selected.has(id));

    const submitReauth = (event: FormEvent<HTMLFormElement>) => {
        event.preventDefault();
        if (password === "" || reauthBusy) return;
        onReauth(email, password);
    };

    return (
        <section className="poph-assistant__tray" aria-label={t("assistant.trayTitle")}>
            <div className="poph-assistant__tray-bar">
                <span className="poph-assistant__tray-count">{readyLabel}</span>
                {count > 0 && (
                    <button
                        type="button"
                        className="poph-assistant__tray-review"
                        aria-expanded={open}
                        onClick={() => onOpenChange(!open)}
                    >
                        {open ? t("assistant.trayHide") : t("assistant.trayReview")}
                    </button>
                )}
                {count > 0 && (
                    <SofaButton
                        type="button"
                        variant="primary"
                        size="sm"
                        loading={busy}
                        disabled={busy || reauthOpen}
                        onClick={() => onApprove(pendingIds)}
                    >
                        {t("assistant.trayApproveAll")}
                    </SofaButton>
                )}
            </div>

            {open && (
                <div className="poph-assistant__tray-body">
                    {pending.length > 0 && (
                        <label className="poph-assistant__tray-all">
                            <input
                                type="checkbox"
                                checked={allSelected}
                                aria-label={t("assistant.traySelectAll")}
                                onChange={(event) => onToggleAll(event.target.checked)}
                            />
                            {t("assistant.traySelectAll")}
                        </label>
                    )}
                    <ul className="poph-assistant__tray-list">
                        {items.map((item) => {
                            const selectable = isSelectable(item);
                            const checked = selectable && selected.has(item.id);
                            return (
                                <li
                                    key={item.id}
                                    className={
                                        selectable
                                            ? "poph-assistant__tray-item"
                                            : "poph-assistant__tray-item poph-assistant__tray-item--settled"
                                    }
                                >
                                    <div className="poph-assistant__tray-item-head">
                                        {selectable ? (
                                            <input
                                                type="checkbox"
                                                checked={checked}
                                                aria-label={t("assistant.traySelectItem", {
                                                    summary: item.summary,
                                                })}
                                                onChange={() => onToggle(item.id)}
                                            />
                                        ) : (
                                            <span className="poph-assistant__tray-item-mark" aria-hidden="true" />
                                        )}
                                        <span className="poph-assistant__tray-item-summary">{item.summary}</span>
                                        <span className="poph-assistant__tray-risk">{item.risk}</span>
                                        {item.destructive && (
                                            <span className="poph-assistant__tray-destructive">
                                                {t("assistant.trayDestructive")}
                                            </span>
                                        )}
                                        {item.state === "stale" && (
                                            <span className="poph-assistant__tray-stale">
                                                {t("assistant.trayStale")}
                                            </span>
                                        )}
                                        {item.state === "applied" && (
                                            <span className="poph-assistant__tray-applied">
                                                {t("assistant.trayApplied")}
                                            </span>
                                        )}
                                        {item.state === "failed" && (
                                            <span className="poph-assistant__tray-failed">
                                                {t("assistant.trayFailed")}
                                            </span>
                                        )}
                                    </div>
                                    {item.diff !== null && item.diff !== "" && (
                                        <pre className="poph-assistant__tray-diff" aria-label={t("assistant.trayDiff")}>
                                            {item.diff}
                                        </pre>
                                    )}
                                </li>
                            );
                        })}
                    </ul>
                    {!reauthOpen && (
                        <div className="poph-assistant__tray-footer">
                            <SofaButton
                                type="button"
                                variant="primary"
                                size="sm"
                                loading={busy}
                                disabled={busy || !someSelected}
                                onClick={() => onApprove(pendingIds.filter((id) => selected.has(id)))}
                            >
                                {t("assistant.trayApprove")}
                            </SofaButton>
                        </div>
                    )}
                </div>
            )}

            {reauthOpen && (
                <form className="poph-assistant__reauth" onSubmit={submitReauth}>
                    <p className="poph-assistant__reauth-title">
                        <IconLock size={14} aria-hidden="true" />
                        {t("assistant.reauthTitle")}
                    </p>
                    <p className="poph-assistant__reauth-description">{t("assistant.reauthDescription")}</p>
                    <label className="poph-assistant__reauth-field">
                        <span>{t("assistant.reauthEmail")}</span>
                        <input
                            type="email"
                            value={email}
                            autoComplete="username"
                            onChange={(event) => setEmail(event.target.value)}
                        />
                    </label>
                    <label className="poph-assistant__reauth-field">
                        <span>{t("assistant.reauthPassword")}</span>
                        <input
                            type="password"
                            value={password}
                            autoComplete="current-password"
                            onChange={(event) => setPassword(event.target.value)}
                        />
                    </label>
                    {reauthError !== null && (
                        <p className="poph-assistant__reauth-error" role="alert">
                            {reauthError}
                        </p>
                    )}
                    <div className="poph-assistant__reauth-actions">
                        <SofaButton
                            type="submit"
                            variant="primary"
                            size="sm"
                            loading={reauthBusy}
                            disabled={reauthBusy || password === ""}
                        >
                            {t("assistant.reauthConfirm")}
                        </SofaButton>
                        <SofaButton
                            type="button"
                            variant="subtle"
                            size="sm"
                            disabled={reauthBusy}
                            onClick={onReauthCancel}
                        >
                            {t("assistant.reauthCancel")}
                        </SofaButton>
                    </div>
                </form>
            )}
        </section>
    );
}
