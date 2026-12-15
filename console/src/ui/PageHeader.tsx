import type { ReactNode } from "react";
import { IconChevronDown } from "@sofacoding/sofa-ui";
import "../styles/page-header.css";

export type PageHeaderProps = {
    title: string;
    leading?: ReactNode;
    titleAddon?: ReactNode;
    count?: number;
    countLabel?: string;
    meta?: ReactNode;
    actions?: ReactNode;
    tabs?: ReactNode;
    className?: string;
};

export function PageHeader({
    title,
    leading,
    titleAddon,
    count,
    countLabel,
    meta,
    actions,
    tabs,
    className,
}: PageHeaderProps) {
    const showCount = count !== undefined && count > 0;
    const hasMeta = meta !== undefined && meta !== null && meta !== false;
    const classes = ["poph-page-header"];
    if (tabs !== undefined) classes.push("poph-page-header--tabs");
    if (className !== undefined) classes.push(className);

    return (
        <header className={classes.join(" ")}>
            <div className="poph-page-header__row">
                <div className="poph-page-header__heading">
                    {leading !== undefined && leading !== null && (
                        <div className="poph-page-header__leading">{leading}</div>
                    )}
                    <div className="poph-page-header__title-group">
                        <h1 className="poph-page-header__title">{title}</h1>
                        {titleAddon !== undefined && titleAddon !== null && titleAddon !== false && (
                            <div className="poph-page-header__title-addon">{titleAddon}</div>
                        )}
                    </div>
                    {showCount && (
                        <span className="poph-page-header__count">
                            <span aria-hidden={countLabel === undefined ? undefined : "true"}>
                                {count}
                            </span>
                            {countLabel !== undefined && (
                                <span className="sofa-visually-hidden">{countLabel}</span>
                            )}
                        </span>
                    )}
                    {hasMeta && <div className="poph-page-header__meta">{meta}</div>}
                </div>
                {actions !== undefined && actions !== null && (
                    <div className="poph-page-header__actions">{actions}</div>
                )}
            </div>
            {tabs !== undefined && <div className="poph-page-header__tabs">{tabs}</div>}
        </header>
    );
}

export type PageHeaderButtonLabelProps = {
    label: string;
    short?: string;
    menu?: boolean;
};

export function PageHeaderButtonLabel({ label, short, menu = false }: PageHeaderButtonLabelProps) {
    return (
        <>
            <span
                className={
                    short === undefined
                        ? "poph-page-header__label"
                        : "poph-page-header__label poph-page-header__label--long"
                }
            >
                {label}
            </span>
            {short !== undefined && (
                <span className="poph-page-header__label-short" aria-hidden="true">
                    {short}
                </span>
            )}
            {menu && (
                <span className="poph-page-header__chevron" aria-hidden="true">
                    <IconChevronDown size={14} />
                </span>
            )}
        </>
    );
}
