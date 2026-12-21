import type { KeyboardEvent, ReactNode } from "react";
import type { Translator } from "../i18n";
import { Icon, type IconName } from "./icons";

export function SetupBrand({ t }: { t: Translator }): ReactNode {
    const brand = t("setup.brand");
    return (
        <div className="setup-brand">
            <span className="setup-brand__mark" aria-hidden="true">
                {brand.slice(0, 1)}
            </span>
            <span className="setup-brand__name">{brand}</span>
        </div>
    );
}

export function StepDots({ current, total, t }: { current: number; total: number; t: Translator }): ReactNode {
    const dots: ReactNode[] = [];
    for (let index = 1; index <= total; index += 1) {
        const className = [
            "setup-steps__dot",
            index <= current ? "setup-steps__dot--on" : "",
            index === current ? "setup-steps__dot--current" : "",
        ]
            .filter((part) => part !== "")
            .join(" ");
        dots.push(<span key={index} className={className} />);
    }
    return (
        <div className="setup-steps">
            <span className="setup-steps__bars" aria-hidden="true">
                {dots}
            </span>
            <span className="setup-steps__label">{t("setup.stepCounter", { current, total })}</span>
        </div>
    );
}

export function SetupHead({
    eyebrow,
    title,
    subtitle,
    titleId,
}: {
    eyebrow: string;
    title: string;
    subtitle?: string;
    titleId: string;
}): ReactNode {
    return (
        <header className="setup-head">
            <p className="setup-eyebrow">{eyebrow}</p>
            <h1 id={titleId} className="setup-title" tabIndex={-1}>
                {title}
            </h1>
            {subtitle !== undefined && <p className="setup-subtitle">{subtitle}</p>}
        </header>
    );
}

const BANNER_ICONS: Record<BannerTone, IconName> = {
    info: "info",
    success: "check_circle",
    warn: "alert",
    danger: "alert",
};

export type BannerTone = "info" | "success" | "warn" | "danger";

export function Banner({
    tone,
    icon,
    children,
}: {
    tone: BannerTone;
    icon?: IconName;
    children: ReactNode;
}): ReactNode {
    const iconName = icon ?? BANNER_ICONS[tone];
    const iconClass = iconName === "loader" ? "setup-banner__icon setup-spin" : "setup-banner__icon";
    return (
        <div className={`setup-banner setup-banner--${tone}`} role={tone === "danger" ? "alert" : "status"}>
            <Icon name={iconName} size={15} className={iconClass} strokeWidth={1.6} />
            <span className="setup-banner__text">{children}</span>
        </div>
    );
}

export function OptionCard({
    selected,
    recommended,
    recommendedLabel,
    icon,
    title,
    body,
    onSelect,
    onKeyDown,
    tabIndex,
    buttonRef,
}: {
    selected: boolean;
    recommended: boolean;
    recommendedLabel: string;
    icon: IconName;
    title: string;
    body: string;
    onSelect: () => void;
    onKeyDown: (event: KeyboardEvent<HTMLButtonElement>) => void;
    tabIndex: number;
    buttonRef?: (node: HTMLButtonElement | null) => void;
}): ReactNode {
    const className = selected ? "setup-option setup-option--selected" : "setup-option";
    return (
        <button
            ref={buttonRef}
            type="button"
            role="radio"
            aria-checked={selected}
            tabIndex={tabIndex}
            className={className}
            onClick={onSelect}
            onKeyDown={onKeyDown}
        >
            <span className="setup-option__tile">
                <Icon name={icon} size={18} strokeWidth={1.6} />
            </span>
            <span className="setup-option__text">
                <span className="setup-option__title-row">
                    <span className="setup-option__title">{title}</span>
                    {recommended && <span className="setup-tag">{recommendedLabel}</span>}
                </span>
                <span className="setup-option__body">{body}</span>
            </span>
            <span className="setup-option__radio" aria-hidden="true" />
        </button>
    );
}

export type CheckRowStatus = "ok" | "fail" | "none";

export function CheckRow({
    label,
    detail,
    status,
}: {
    label: string;
    detail: string;
    status: CheckRowStatus;
}): ReactNode {
    const className =
        status === "ok" ? "setup-check-row" : `setup-check-row setup-check-row--${status}`;
    return (
        <li className={className}>
            {status === "none" ? (
                <span className="setup-check-row__dot" aria-hidden="true" />
            ) : (
                <Icon
                    name={status === "ok" ? "check_circle" : "x_circle"}
                    size={16}
                    className="setup-check-row__icon"
                    strokeWidth={1.7}
                />
            )}
            <span className="setup-check-row__text">
                <span className="setup-check-row__label">{label}</span>
                <span className="setup-check-row__detail">{detail}</span>
            </span>
        </li>
    );
}

export type InstallRowStatus = "pending" | "active" | "done" | "error";

export function InstallRow({
    label,
    status,
    detail,
    detailTone,
}: {
    label: string;
    status: InstallRowStatus;
    detail?: string;
    detailTone?: "success" | "danger" | "muted";
}): ReactNode {
    const detailClass = `setup-install-row__detail setup-install-row__detail--${detailTone ?? "muted"}`;
    return (
        <li className={`setup-install-row setup-install-row--${status}`}>
            {status === "pending" ? (
                <span className="setup-install-row__dot" aria-hidden="true" />
            ) : (
                <Icon
                    name={status === "done" ? "check_circle" : status === "active" ? "loader" : "x_circle"}
                    size={15}
                    className={
                        status === "active"
                            ? "setup-install-row__icon setup-spin"
                            : "setup-install-row__icon"
                    }
                    strokeWidth={1.7}
                />
            )}
            <span className="setup-install-row__label">{label}</span>
            {detail !== undefined && <span className={detailClass}>{detail}</span>}
        </li>
    );
}
