import type { ReactNode } from "react";
import { IconChevronDown } from "@sofacoding/sofa-ui";
import "../styles/page-header.css";

export type PageHeaderProps = {
    /** The screen name; always the same text as its item in the side menu. */
    title: string;
    /** Item count shown next to the title; hidden when absent or zero. */
    count?: number;
    /** What the count means, read by screen readers instead of the bare number. */
    countLabel?: string;
    /** Extra details beside the title (a tag, a status). */
    meta?: ReactNode;
    /** Buttons on the right of the title line, primary last. */
    actions?: ReactNode;
    /** Tabs below the title line; their rule is the header's only divider. */
    tabs?: ReactNode;
};

/** The single title line every Console list and settings screen starts with. */
export function PageHeader({ title, count, countLabel, meta, actions, tabs }: PageHeaderProps) {
    const showCount = count !== undefined && count > 0;
    const hasMeta = meta !== undefined && meta !== null && meta !== false;

    return (
        <header className={tabs === undefined ? "poph-page-header" : "poph-page-header poph-page-header--tabs"}>
            <div className="poph-page-header__row">
                <div className="poph-page-header__heading">
                    <h1 className="poph-page-header__title">{title}</h1>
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
    /** The full label; it stays the button's accessible name at every width. */
    label: string;
    /** Shorter label shown on narrow screens. */
    short?: string;
    /** Adds the chevron of a button that opens a menu. */
    menu?: boolean;
};

/** Button content for header actions: full or short label and the menu chevron. */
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
